//! Leaf implementation of lazy DOM/frame locators bound only to [`TabCore`].

use std::fmt;
use std::pin::Pin;
use std::time::Duration;

use base64::Engine as _;
use serde::Serialize;
use serde_json::{Value, json};

use super::core::{TabCore, trace_masked, trace_no_detail};
use super::frames::{self, Scope, is_frame_gone, is_frames_request};
use super::input::{Button, Key, Keyboard, Mouse};
use super::types::{ElementInfo, OffsetFrom, Point, Rect, SelectBy, State};
use crate::base::selectors::{Selector, xpath_root_branch};
use crate::error::{ErrorKind, SeleniumBaseError};

/// One step of a locator chain: find within the previous step's matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Step {
    #[serde(serialize_with = "serialize_lookup_form")]
    selector: Selector,
    visible: bool,
    nth: Option<usize>,
    last: bool,
    confine: bool,
}

fn serialize_lookup_form<S: serde::Serializer>(
    selector: &Selector,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    Serialize::serialize(&*selector.lookup_form(), serializer)
}

#[derive(Clone, Copy)]
enum FrameOrigin {
    Skip,
    Include,
}

impl Step {
    fn new(selector: Selector) -> Self {
        Self {
            confine: matches!(&*selector.lookup_form(), Selector::XPath(xpath) if xpath_root_branch(xpath).is_some()),
            selector,
            visible: false,
            nth: None,
            last: false,
        }
    }
}

/// How many frames a locator enters one inside the other, at most.
const MAX_FRAME_DEPTH: usize = 8;

/// How many times a locator looks again when a frame goes away while being entered.
const FRAME_ATTEMPTS: usize = 3;

struct Located {
    scope: Scope,
    chain: Vec<Step>,
}

/// Leaf locator bound to [`TabCore`] so expectations, resilient locators, and
/// `Locator` share logic without mutual cycles with `Page`.
#[derive(Debug, Clone)]
pub(crate) struct LocatorCore {
    tab: TabCore,
    chain: Vec<Step>,
    timeout: Duration,
    strict: bool,
}

impl fmt::Display for LocatorCore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, step) in self.chain.iter().enumerate() {
            if index > 0 {
                f.write_str(" >> ")?;
            }
            write!(f, "{}", step.selector)?;
            let mut modifiers = Vec::new();
            if step.visible {
                modifiers.push("visible".to_owned());
            }
            if let Some(nth) = step.nth {
                modifiers.push(format!("nth={nth}"));
            }
            if step.last {
                modifiers.push("last".to_owned());
            }
            if !modifiers.is_empty() {
                write!(f, " [{}]", modifiers.join(", "))?;
            }
        }
        Ok(())
    }
}

impl LocatorCore {
    pub(crate) fn new(tab: TabCore, selector: Selector) -> Self {
        let timeout = tab.timeout();
        Self {
            tab,
            chain: vec![Step::new(selector)],
            strict: false,
            timeout,
        }
    }

    /// How long actions on this locator wait for an element to be ready.
    pub(crate) fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Polls `check` against this locator's tab until `true` or `timeout`.
    pub(crate) async fn poll<F, Fut>(
        &self,
        timeout: Duration,
        check: F,
    ) -> Result<bool, SeleniumBaseError>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<bool, SeleniumBaseError>>,
    {
        self.tab.poll(timeout, check).await
    }

    /// Returns a locator that waits `timeout` instead of the tab default.
    pub(crate) fn with_timeout(&self, timeout: Duration) -> Self {
        Self {
            timeout,
            ..self.clone()
        }
    }

    /// Returns a locator that fails when it matches more than one element.
    pub(crate) fn strict(&self) -> Self {
        Self {
            strict: true,
            ..self.clone()
        }
    }

    /// Searches inside the elements this locator matches.
    pub(crate) fn locator(&self, selector: Selector) -> Self {
        let mut next = self.clone();
        next.chain.push(Step::new(selector));
        next
    }

    /// Keeps only the match at `index` (zero-based).
    pub(crate) fn nth(&self, index: usize) -> Self {
        self.narrowed(|step| {
            step.nth = Some(index);
            step.last = false;
        })
    }

    /// Keeps only the first match.
    pub(crate) fn first(&self) -> Self {
        self.nth(0)
    }

    /// Keeps only the last match.
    pub(crate) fn last(&self) -> Self {
        self.narrowed(|step| {
            step.last = true;
            step.nth = None;
        })
    }

    /// Keeps only matches that are currently visible.
    pub(crate) fn visible(&self) -> Self {
        self.narrowed(|step| step.visible = true)
    }

    /// Moves to the parent of each match.
    pub(crate) fn parent(&self) -> Self {
        self.locator(Selector::xpath(".."))
    }

    fn narrowed(&self, change: impl FnOnce(&mut Step)) -> Self {
        let mut next = self.clone();
        if let Some(step) = next.chain.last_mut() {
            change(step);
        }
        next
    }

    fn mouse(&self) -> Mouse {
        Mouse::new(self.tab.clone())
    }

    fn keyboard(&self) -> Keyboard {
        Keyboard::new(self.tab.clone())
    }

    fn chain_json(&self) -> Result<String, SeleniumBaseError> {
        Ok(serde_json::to_string(&self.chain)?)
    }

    async fn traced<T>(
        &self,
        name: &'static str,
        detail: impl FnOnce() -> Option<String>,
        body: impl Future<Output = Result<T, SeleniumBaseError>>,
    ) -> Result<T, SeleniumBaseError> {
        self.tab
            .traced(name, || self.to_string(), detail, body)
            .await
    }

    pub(crate) async fn with_element(&self, body: &str) -> Result<Value, SeleniumBaseError> {
        let (value, _) = self.run_element(body, FrameOrigin::Skip).await?;
        Ok(value)
    }

    fn element_script(chain: &str, body: &str) -> String {
        format!("(() => {{ const el = __sbcdp.one({chain}); {body} }})()")
    }

    async fn run_element(
        &self,
        body: &str,
        origin: FrameOrigin,
    ) -> Result<(Value, Point), SeleniumBaseError> {
        self.check_strict().await?;
        self.eval(
            |chain| Self::element_script(chain, body),
            || Err(SeleniumBaseError::element_not_found(self.to_string())),
            origin,
        )
        .await
    }

    async fn eval(
        &self,
        build: impl Fn(&str) -> String,
        empty: impl FnOnce() -> Result<Value, SeleniumBaseError>,
        origin: FrameOrigin,
    ) -> Result<(Value, Point), SeleniumBaseError> {
        let label = self.to_string();
        match self
            .tab
            .eval_labelled(&label, &build(&self.chain_json()?))
            .await
        {
            Err(error) if is_frames_request(&error) => {}
            other => return other.map(|value| (value, Point::default())),
        }
        let mut gone = None;
        for _ in 0..FRAME_ATTEMPTS {
            match self.in_frame(&label, &build, origin).await {
                Ok(Some(found)) => return Ok(found),
                Ok(None) => return empty().map(|value| (value, Point::default())),
                Err(error) if is_frame_gone(&error) => gone = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(gone.unwrap_or_else(|| {
            SeleniumBaseError::cdp_driver("a frame changed while the locator entered it")
        }))
    }

    async fn in_frame(
        &self,
        label: &str,
        build: &impl Fn(&str) -> String,
        origin: FrameOrigin,
    ) -> Result<Option<(Value, Point)>, SeleniumBaseError> {
        let Some(found) = self
            .locate(frames::main_scope(&self.tab), self.chain.clone(), 0)
            .await?
        else {
            return Ok(None);
        };
        let ran = async {
            if matches!(origin, FrameOrigin::Include) {
                frames::reveal_scope(&self.tab, &found.scope).await?;
            }
            let script = build(&serde_json::to_string(&found.chain)?);
            let value = frames::eval_in(&self.tab, &found.scope, label, &script).await?;
            let at = if matches!(origin, FrameOrigin::Include) {
                frames::settle_scope(&self.tab, &found.scope).await?;
                frames::scope_origin(&self.tab, &found.scope).await?
            } else {
                Point::default()
            };
            Ok::<_, SeleniumBaseError>((value, at))
        }
        .await;
        if matches!(&ran, Err(error) if is_frame_gone(error)) {
            frames::forget_scope(&self.tab, &found.scope);
        }
        frames::release_scope(&self.tab, &found.scope).await;
        ran.map(Some)
    }

    fn locate(
        &self,
        scope: Scope,
        chain: Vec<Step>,
        depth: usize,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Located>, SeleniumBaseError>> + Send + '_>> {
        Box::pin(async move {
            if depth >= MAX_FRAME_DEPTH {
                return Ok(None);
            }
            let label = self.to_string();
            let chain_json = serde_json::to_string(&chain)?;
            let steps = frames::blocked_steps(&self.tab, &scope, &label, &chain_json).await?;
            for (index, step) in steps.into_iter().enumerate() {
                let Some(object) =
                    frames::frame_element(&self.tab, &scope, &chain_json, index).await?
                else {
                    continue;
                };
                let Some(inside) = frames::enter_frame(&self.tab, &scope, object).await? else {
                    continue;
                };
                let rest = chain.get(step..).unwrap_or_default().to_vec();
                let probe = format!("__sbcdp.resolve({}).length", serde_json::to_string(&rest)?);
                match frames::eval_in(&self.tab, &inside, &label, &probe).await {
                    Ok(count) if count.as_u64().unwrap_or_default() > 0 => {
                        return Ok(Some(Located {
                            scope: inside,
                            chain: rest,
                        }));
                    }
                    Ok(_) => {}
                    Err(error) if is_frames_request(&error) => {
                        if let Some(found) = self.locate(inside.clone(), rest, depth + 1).await? {
                            return Ok(Some(found));
                        }
                    }
                    Err(error) if is_frame_gone(&error) => frames::forget_scope(&self.tab, &inside),
                    Err(error) => return Err(error),
                }
                frames::release_holder(&self.tab, &inside).await;
            }
            Ok(None)
        })
    }

    async fn check_strict(&self) -> Result<(), SeleniumBaseError> {
        let picked = self
            .chain
            .last()
            .is_some_and(|step| step.nth.is_some() || step.last);
        if !self.strict || picked {
            return Ok(());
        }
        let count = self
            .count_in_frames(frames::main_scope(&self.tab), self.chain.clone(), 0)
            .await?;
        if count > 1 {
            return Err(SeleniumBaseError::strict_mode_violation(
                self.to_string(),
                count,
            ));
        }
        Ok(())
    }

    fn count_in_frames(
        &self,
        scope: Scope,
        chain: Vec<Step>,
        depth: usize,
    ) -> Pin<Box<dyn Future<Output = Result<usize, SeleniumBaseError>> + Send + '_>> {
        Box::pin(async move {
            if depth >= MAX_FRAME_DEPTH {
                return Ok(0);
            }
            let label = self.to_string();
            let chain_json = serde_json::to_string(&chain)?;
            let search = format!("__sbcdp.search({chain_json}).length");
            let here = frames::eval_in(&self.tab, &scope, &label, &search).await?;
            let mut total = here
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or_default();
            let steps = frames::blocked_steps(&self.tab, &scope, &label, &chain_json).await?;
            for (index, step) in steps.into_iter().enumerate() {
                let Some(object) =
                    frames::frame_element(&self.tab, &scope, &chain_json, index).await?
                else {
                    continue;
                };
                let Some(inside) = frames::enter_frame(&self.tab, &scope, object).await? else {
                    continue;
                };
                let rest = chain.get(step..).unwrap_or_default().to_vec();
                match self.count_in_frames(inside.clone(), rest, depth + 1).await {
                    Ok(count) => total += count,
                    Err(error) if is_frame_gone(&error) => frames::forget_scope(&self.tab, &inside),
                    Err(error) => return Err(error),
                }
                frames::release_holder(&self.tab, &inside).await;
            }
            Ok(total)
        })
    }

    pub(crate) async fn count(&self) -> Result<usize, SeleniumBaseError> {
        let (count, _) = self
            .eval(
                |chain| format!("__sbcdp.resolve({chain}).length"),
                || Ok(json!(0)),
                FrameOrigin::Skip,
            )
            .await?;
        Ok(count
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or_default())
    }

    pub(crate) async fn is_in_state(&self, state: State) -> Result<bool, SeleniumBaseError> {
        let probe = |chain: &str| match state {
            State::Present => format!("__sbcdp.resolve({chain}).length > 0"),
            State::Absent => format!("__sbcdp.resolve({chain}).length === 0"),
            State::Visible => format!("__sbcdp.resolve({chain}).some(__sbcdp.visible)"),
            State::Hidden => format!("!__sbcdp.resolve({chain}).some(__sbcdp.visible)"),
        };
        let none = matches!(state, State::Absent | State::Hidden);
        self.check_strict().await?;
        let (answer, _) = self
            .eval(probe, || Ok(Value::Bool(none)), FrameOrigin::Skip)
            .await?;
        Ok(answer == Value::Bool(true))
    }

    pub(crate) async fn wait_for(&self, state: State) -> Result<(), SeleniumBaseError> {
        let reached = self
            .tab
            .poll(self.timeout, || async { self.is_in_state(state).await })
            .await?;
        if reached {
            Ok(())
        } else {
            Err(SeleniumBaseError::wait_timeout(
                format!("{self} {}", state.describe()),
                Some(self.timeout),
            ))
        }
    }

    async fn wait_present(&self) -> Result<(), SeleniumBaseError> {
        match self.wait_for(State::Present).await {
            Err(error) if error.is_wait_timeout() => {
                Err(SeleniumBaseError::element_not_found(self.to_string()))
            }
            other => other,
        }
    }

    async fn wait_actionable(&self) -> Result<(), SeleniumBaseError> {
        if self.wait_for(State::Visible).await.is_ok() {
            return Ok(());
        }
        if self.is_in_state(State::Present).await? {
            Err(SeleniumBaseError::element_not_interactable(
                self.to_string(),
                format!("it was still not visible after {:?}", self.timeout),
            ))
        } else {
            Err(SeleniumBaseError::element_not_found(self.to_string()))
        }
    }

    pub(crate) async fn actionable_center(&self) -> Result<Point, SeleniumBaseError> {
        self.wait_actionable().await?;
        let (center, origin) = self
            .run_element("return __sbcdp.center(el);", FrameOrigin::Include)
            .await?;
        Ok(Point {
            x: center["x"].as_f64().unwrap_or_default() + origin.x,
            y: center["y"].as_f64().unwrap_or_default() + origin.y,
        })
    }

    pub(crate) async fn all(&self) -> Result<Vec<Self>, SeleniumBaseError> {
        Ok((0..self.count().await?)
            .map(|index| self.nth(index))
            .collect())
    }

    pub(crate) async fn all_waiting(&self) -> Result<Vec<Self>, SeleniumBaseError> {
        let every = Self {
            strict: false,
            ..self.clone()
        };
        self.tab
            .poll(self.timeout, || async {
                every.is_in_state(State::Present).await
            })
            .await?;
        self.all().await
    }

    pub(crate) async fn info(&self) -> Result<ElementInfo, SeleniumBaseError> {
        self.wait_present().await?;
        let value = self.with_element("return __sbcdp.info(el);").await?;
        Ok(parse_info(&value))
    }

    pub(crate) async fn infos(&self) -> Result<Vec<ElementInfo>, SeleniumBaseError> {
        let (value, _) = self
            .eval(
                |chain| format!("__sbcdp.resolve({chain}).map(__sbcdp.info)"),
                || Ok(json!([])),
                FrameOrigin::Skip,
            )
            .await?;
        Ok(value
            .as_array()
            .map_or_default(|items| items.iter().map(parse_info).collect()))
    }

    pub(crate) async fn text(&self) -> Result<String, SeleniumBaseError> {
        self.wait_present().await?;
        let value = self.with_element("return __sbcdp.fieldText(el);").await?;
        Ok(value.as_str().unwrap_or_default().to_owned())
    }

    pub(crate) async fn numeric_text(&self) -> Result<String, SeleniumBaseError> {
        self.wait_present().await?;
        let found = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        self.tab
            .poll(self.timeout, || {
                let found = std::sync::Arc::clone(&found);
                async move {
                    let value = self.with_element("return __sbcdp.fieldText(el);").await?;
                    let trimmed = value.as_str().unwrap_or_default().trim();
                    if !trimmed.is_empty() && trimmed.parse::<f64>().is_ok_and(f64::is_finite) {
                        if let Ok(mut slot) = found.lock() {
                            *slot = Some(trimmed.to_owned());
                        }
                        return Ok(true);
                    }
                    Ok(false)
                }
            })
            .await?;
        let result = found.lock().ok().and_then(|mut slot| slot.take());
        Ok(result.unwrap_or_default())
    }

    pub(crate) async fn highlight_if_visible(&self) -> Result<bool, SeleniumBaseError> {
        if self.is_in_state(State::Visible).await? {
            self.flash().await?;
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) async fn html(&self) -> Result<String, SeleniumBaseError> {
        self.wait_present().await?;
        let value = self.with_element("return el.outerHTML;").await?;
        Ok(value.as_str().unwrap_or_default().to_owned())
    }

    pub(crate) async fn attribute(&self, name: &str) -> Result<Option<String>, SeleniumBaseError> {
        self.wait_present().await?;
        let name = serde_json::to_string(name)?;
        let value = self
            .with_element(&format!("return el.getAttribute({name});"))
            .await?;
        Ok(value.as_str().map(str::to_owned))
    }

    pub(crate) async fn bounding_box(&self) -> Result<Rect, SeleniumBaseError> {
        Ok(self.info().await?.rect)
    }

    pub(crate) async fn viewport_rect(&self) -> Result<Rect, SeleniumBaseError> {
        self.wait_present().await?;
        let rect = self
            .with_element(
                "const r = el.getBoundingClientRect(); \
                 return { x: r.left, y: r.top, width: r.width, height: r.height };",
            )
            .await?;
        Ok(Rect {
            x: rect["x"].as_f64().unwrap_or_default(),
            y: rect["y"].as_f64().unwrap_or_default(),
            width: rect["width"].as_f64().unwrap_or_default(),
            height: rect["height"].as_f64().unwrap_or_default(),
        })
    }

    pub(crate) async fn is_visible(&self) -> Result<bool, SeleniumBaseError> {
        self.is_in_state(State::Visible).await
    }

    pub(crate) async fn exists(&self) -> Result<bool, SeleniumBaseError> {
        self.is_in_state(State::Present).await
    }

    pub(crate) async fn is_checked(&self) -> Result<bool, SeleniumBaseError> {
        self.wait_present().await?;
        Ok(self.with_element("return !!el.checked;").await? == Value::Bool(true))
    }

    pub(crate) async fn is_selected(&self) -> Result<bool, SeleniumBaseError> {
        self.wait_present().await?;
        Ok(self
            .with_element("return !!(el.selected || el.checked);")
            .await?
            == Value::Bool(true))
    }

    pub(crate) async fn is_enabled(&self) -> Result<bool, SeleniumBaseError> {
        self.wait_present().await?;
        Ok(self.with_element("return !el.disabled;").await? == Value::Bool(true))
    }

    pub(crate) async fn click(&self) -> Result<(), SeleniumBaseError> {
        self.traced("click", trace_no_detail, self.click_step())
            .await
    }

    async fn click_step(&self) -> Result<(), SeleniumBaseError> {
        let at = self.actionable_center().await?;
        self.mouse().click(at).await
    }

    pub(crate) async fn double_click(&self) -> Result<(), SeleniumBaseError> {
        self.traced("double_click", trace_no_detail, async {
            let at = self.actionable_center().await?;
            self.mouse().double_click(at).await
        })
        .await
    }

    pub(crate) async fn right_click(&self) -> Result<(), SeleniumBaseError> {
        self.traced("right_click", trace_no_detail, async {
            let at = self.actionable_center().await?;
            self.mouse().right_click(at).await
        })
        .await
    }

    pub(crate) async fn hover(&self) -> Result<(), SeleniumBaseError> {
        self.traced("hover", trace_no_detail, async {
            let at = self.actionable_center().await?;
            self.mouse().move_to(at).await
        })
        .await
    }

    pub(crate) async fn click_and_hold(&self, hold: Duration) -> Result<(), SeleniumBaseError> {
        self.traced(
            "click_and_hold",
            || Some(format!("hold {} ms", hold.as_millis())),
            async {
                let at = self.actionable_center().await?;
                let mouse = self.mouse();
                mouse.move_to(at).await?;
                mouse.down(at, Button::Left).await?;
                tokio::time::sleep(hold).await;
                mouse.up(at, Button::Left).await
            },
        )
        .await
    }

    pub(crate) async fn drag_to(&self, target: &Self) -> Result<(), SeleniumBaseError> {
        self.traced("drag_to", || Some(format!("onto {target}")), async {
            let from = self.actionable_center().await?;
            let to = target.actionable_center().await?;
            self.mouse().drag(from, to).await
        })
        .await
    }

    pub(crate) async fn focus(&self) -> Result<(), SeleniumBaseError> {
        self.traced("focus", trace_no_detail, self.focus_step())
            .await
    }

    async fn focus_step(&self) -> Result<(), SeleniumBaseError> {
        self.wait_actionable().await?;
        self.with_element("__sbcdp.focus(el); return null;").await?;
        Ok(())
    }

    pub(crate) async fn clear(&self) -> Result<(), SeleniumBaseError> {
        self.traced("clear", trace_no_detail, self.clear_step())
            .await
    }

    async fn clear_step(&self) -> Result<(), SeleniumBaseError> {
        self.wait_actionable().await?;
        self.with_element("__sbcdp.focus(el); __sbcdp.setValue(el, ''); return null;")
            .await?;
        Ok(())
    }

    pub(crate) async fn fill(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.traced("fill", trace_masked, async {
            self.clear_step().await?;
            self.keyboard().insert_text(text).await
        })
        .await
    }

    pub(crate) async fn send_keys(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.traced("send_keys", trace_masked, async {
            self.focus_step().await?;
            self.with_element("__sbcdp.caretToEnd(el); return null;")
                .await?;
            self.keyboard().type_text(text).await
        })
        .await
    }

    pub(crate) async fn type_text(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.traced("type_text", trace_masked, async {
            self.clear_step().await?;
            self.keyboard().type_text(text).await
        })
        .await
    }

    pub(crate) async fn set_value(&self, value: &str) -> Result<(), SeleniumBaseError> {
        self.traced("set_value", trace_masked, async {
            self.wait_actionable().await?;
            let value = serde_json::to_string(value)?;
            self.with_element(&format!(
                "__sbcdp.focus(el); __sbcdp.setValue(el, {value}); return null;"
            ))
            .await?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn press(&self, key: Key) -> Result<(), SeleniumBaseError> {
        self.traced("press", || Some(format!("{key:?}")), async {
            self.focus_step().await?;
            self.keyboard().press(key).await
        })
        .await
    }

    pub(crate) async fn select_option(&self, by: SelectBy<'_>) -> Result<(), SeleniumBaseError> {
        self.traced("select_option", || Some(format!("{by:?}")), async {
            self.wait_actionable().await?;
            let (kind, wanted) = match by {
                SelectBy::Text(text) => ("text", text.to_owned()),
                SelectBy::Value(value) => ("value", value.to_owned()),
                SelectBy::Index(index) => ("index", index.to_string()),
            };
            let wanted = serde_json::to_string(&wanted)?;
            self.with_element(&format!(
                "__sbcdp.selectOption(el, '{kind}', {wanted}); return null;"
            ))
            .await?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn check(&self) -> Result<(), SeleniumBaseError> {
        self.traced("check", trace_no_detail, self.set_checked_step(true))
            .await
    }

    pub(crate) async fn uncheck(&self) -> Result<(), SeleniumBaseError> {
        self.traced("uncheck", trace_no_detail, self.set_checked_step(false))
            .await
    }

    pub(crate) async fn set_checked(&self, checked: bool) -> Result<(), SeleniumBaseError> {
        self.traced(
            "set_checked",
            || Some(format!("checked={checked}")),
            self.set_checked_step(checked),
        )
        .await
    }

    async fn set_checked_step(&self, checked: bool) -> Result<(), SeleniumBaseError> {
        if self.is_checked().await? != checked {
            self.click_step().await?;
        }
        Ok(())
    }

    pub(crate) async fn submit(&self) -> Result<(), SeleniumBaseError> {
        self.traced("submit", trace_no_detail, async {
            self.wait_present().await?;
            self.with_element(
                "const form = el.form || el.closest('form'); \
                 if (!form) { \
                     throw new Error('sbcdp:not-interactable:the element is not inside a form'); \
                 } \
                 form.requestSubmit(); return null;",
            )
            .await?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn scroll_into_view(&self) -> Result<(), SeleniumBaseError> {
        self.traced("scroll_into_view", trace_no_detail, async {
            self.wait_present().await?;
            self.with_element(
                "el.scrollIntoView({block:'center', inline:'center', behavior:'instant'}); \
                 return null;",
            )
            .await?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn set_attribute(
        &self,
        name: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        let name = serde_json::to_string(name)?;
        let value = serde_json::to_string(value)?;
        self.check_strict().await?;
        self.eval(
            |chain| {
                format!("__sbcdp.resolve({chain}).forEach(e => e.setAttribute({name}, {value}))")
            },
            || Ok(Value::Null),
            FrameOrigin::Skip,
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn remove(&self) -> Result<(), SeleniumBaseError> {
        self.check_strict().await?;
        self.eval(
            |chain| format!("__sbcdp.resolve({chain}).forEach(e => e.remove())"),
            || Ok(Value::Null),
            FrameOrigin::Skip,
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn flash(&self) -> Result<(), SeleniumBaseError> {
        self.wait_present().await?;
        self.with_element("__sbcdp.flash(el); return null;").await?;
        Ok(())
    }

    pub(crate) async fn flash_with(
        &self,
        color: &str,
        duration: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_present().await?;
        let color = serde_json::to_string(color)?;
        let millis = duration.as_millis();
        self.with_element(&format!(
            "__sbcdp.flash(el, {color}, {millis}); return null;"
        ))
        .await?;
        Ok(())
    }

    pub(crate) async fn screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.scroll_into_view().await?;
        let rect = self.bounding_box().await?;
        let response = self
            .tab
            .execute(
                "Page.captureScreenshot",
                json!({
                    "format": "png",
                    "captureBeyondViewport": true,
                    "clip": { "x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height, "scale": 1 },
                }),
            )
            .await?;
        let data = response["data"]
            .as_str()
            .ok_or_else(|| SeleniumBaseError::screenshot("the browser returned no image data"))?;
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| {
                SeleniumBaseError::new(
                    ErrorKind::Screenshot(format!("the image data was not valid base64: {e:#}")),
                    e,
                )
            })
    }

    pub(crate) async fn click_with_offset(
        &self,
        x: f64,
        y: f64,
        from: OffsetFrom,
    ) -> Result<(), SeleniumBaseError> {
        let middle = self.actionable_center().await?;
        let origin = if from == OffsetFrom::Center {
            middle
        } else {
            let size = self.bounding_box().await?;
            Point {
                x: middle.x - size.width / 2.0,
                y: middle.y - size.height / 2.0,
            }
        };
        self.mouse()
            .click(Point {
                x: origin.x + x,
                y: origin.y + y,
            })
            .await
    }

    pub(crate) async fn click_if_visible(&self) -> Result<bool, SeleniumBaseError> {
        self.click_if_visible_with_timeout(Duration::ZERO).await
    }

    pub(crate) async fn click_if_visible_with_timeout(
        &self,
        timeout: Duration,
    ) -> Result<bool, SeleniumBaseError> {
        match self.with_timeout(timeout).wait_for(State::Visible).await {
            Ok(()) => {}
            Err(error) if error.is_wait_timeout() => return Ok(false),
            Err(error) => return Err(error),
        }
        match self.with_timeout(Duration::ZERO).click().await {
            Ok(()) => Ok(true),
            Err(error) if error.is_element_not_found() || error.is_element_not_interactable() => {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) async fn screen_rect(&self) -> Result<Rect, SeleniumBaseError> {
        let element = self.bounding_box().await?;
        let metrics: [f64; 6] = self
            .tab
            .evaluate_as(crate::base::geometry::WINDOW_METRICS_SCRIPT)
            .await?;
        Ok(crate::base::geometry::screen_rect(element, metrics))
    }

    pub(crate) async fn urls(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let base = url::Url::parse(&self.tab.url().await?).ok();
        let mut found = vec![self.info().await?];
        found.extend(self.locator("[href], [src]".into()).infos().await?);

        let mut seen = std::collections::BTreeSet::new();
        let mut urls = Vec::new();
        for info in found {
            for attribute in ["href", "src"] {
                let Some(url) = info
                    .attributes
                    .get(attribute)
                    .and_then(|raw| absolute_url(raw, base.as_ref()))
                else {
                    continue;
                };
                if seen.insert(url.clone()) {
                    urls.push(url);
                }
            }
        }
        Ok(urls)
    }
}

fn parse_info(value: &Value) -> ElementInfo {
    let rect = &value["rect"];
    ElementInfo {
        tag: value["tag"].as_str().unwrap_or_default().to_owned(),
        text: value["text"].as_str().unwrap_or_default().to_owned(),
        html: value["html"].as_str().unwrap_or_default().to_owned(),
        attributes: value["attributes"].as_object().map_or_default(|attrs| {
            attrs
                .iter()
                .map(|(name, value)| (name.clone(), value.as_str().unwrap_or_default().to_owned()))
                .collect()
        }),
        rect: Rect {
            x: rect["x"].as_f64().unwrap_or_default(),
            y: rect["y"].as_f64().unwrap_or_default(),
            width: rect["width"].as_f64().unwrap_or_default(),
            height: rect["height"].as_f64().unwrap_or_default(),
        },
        visible: value["visible"].as_bool().unwrap_or_default(),
    }
}

/// `raw` resolved against `base`, if it is a link a browser could follow.
fn absolute_url(raw: &str, base: Option<&url::Url>) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.starts_with('#') {
        return None;
    }
    let url = match base {
        Some(base) => base.join(raw).ok()?,
        None => url::Url::parse(raw).ok()?,
    };
    matches!(url.scheme(), "http" | "https" | "ftp" | "file").then(|| url.into())
}

#[cfg(test)]
mod url_tests {
    use crate::sb_cdp::locator_core::*;

    fn base() -> Option<url::Url> {
        url::Url::parse("https://shop.example/dir/page.html").ok()
    }

    #[test]
    fn relative_links_resolve_against_the_page() {
        assert_eq!(
            absolute_url("/home", base().as_ref()).as_deref(),
            Some("https://shop.example/home")
        );
        assert_eq!(
            absolute_url("sub.html?q=1#top", base().as_ref()).as_deref(),
            Some("https://shop.example/dir/sub.html?q=1#top")
        );
        assert_eq!(
            absolute_url("//cdn.example/a.js", base().as_ref()).as_deref(),
            Some("https://cdn.example/a.js")
        );
    }

    #[test]
    fn fragments_scripts_and_blanks_are_not_urls() {
        for raw in ["", "   ", "#section", "javascript:void(0)", "mailto:a@b.c"] {
            assert_eq!(absolute_url(raw, base().as_ref()), None, "{raw:?}");
        }
    }

    #[test]
    fn without_a_page_url_only_absolute_links_survive() {
        assert_eq!(absolute_url("/relative", None), None);
        assert_eq!(
            absolute_url("https://example.com/a", None).as_deref(),
            Some("https://example.com/a")
        );
    }
}

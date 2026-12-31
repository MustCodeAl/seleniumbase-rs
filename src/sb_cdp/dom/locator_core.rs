//! Leaf implementation of lazy DOM/frame locators bound only to [`TabCore`].

use std::borrow::Cow;
use std::fmt;
use std::pin::Pin;
use std::time::Duration;

use base64::Engine as _;
use serde::Serialize;
use serde::ser::SerializeSeq;
use serde_json::{Value, json};

use super::core::{MASKED_TEXT, TabCore};
use super::frames::{self, Scope, is_frame_gone, is_frames_request};
use super::input::{Button, Key, Keyboard, Mouse};
use super::types::{ElementInfo, OffsetFrom, Point, Rect, SelectBy, State};
use crate::base::selectors::{Selector, xpath_root_branch};
use crate::error::{ErrorKind, SeleniumBaseError};

/// Detail closure for traced actions with no detail text.
fn trace_no_detail() -> Option<String> {
    None
}

/// Detail closure for traced actions whose typed text is never recorded.
#[expect(
    clippy::unnecessary_wraps,
    reason = "passed directly as detail callback matching trace_no_detail for TabCore::traced"
)]
fn trace_masked() -> Option<String> {
    Some(MASKED_TEXT.to_owned())
}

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScriptEncoding {
    /// Emits a plain JSON CSS string when this is a single plain CSS step
    /// (bypassing step-chain/Set/Array allocation in `helper.js`), or the full
    /// step array otherwise. Suitable for `resolve(...).length`, `one(...)`,
    /// `.forEach(...)`, and `NodeList`-safe scripts.
    SelectorOrChain,
    /// Always emits the full step array so `resolve(...)` returns a JS `Array`
    /// (required by callers invoking `.some(...)` or `.map(...)`).
    ChainArray,
}

#[derive(Clone, Copy)]
enum ActionableMiss {
    Absent,
    Hidden,
}

#[derive(Clone, Copy)]
enum ActionableProbe {
    Ready(Point),
    Miss(ActionableMiss),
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

/// Inline-first locator step chain so single-step locators make zero heap allocations.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StepChain {
    first: Step,
    rest: Vec<Step>,
}

impl StepChain {
    const fn single(first: Step) -> Self {
        Self {
            first,
            rest: Vec::new(),
        }
    }

    fn push(&mut self, step: Step) {
        self.rest.push(step);
    }

    fn last(&self) -> &Step {
        self.rest.last().unwrap_or(&self.first)
    }

    fn last_mut(&mut self) -> &mut Step {
        self.rest.last_mut().unwrap_or(&mut self.first)
    }

    fn iter(&self) -> impl Iterator<Item = &Step> {
        std::iter::once(&self.first).chain(self.rest.iter())
    }

    fn to_vec(&self) -> Vec<Step> {
        let mut steps = Vec::with_capacity(1 + self.rest.len());
        steps.push(self.first.clone());
        steps.extend(self.rest.iter().cloned());
        steps
    }

    /// Returns the plain CSS selector when this single-step chain needs no
    /// visibility filter, positional narrowing, or `::shadow` traversal.
    fn plain_css(&self) -> Option<Cow<'_, str>> {
        if !self.rest.is_empty()
            || self.first.visible
            || self.first.last
            || self.first.nth.is_some()
        {
            return None;
        }
        match self.first.selector.lookup_form() {
            Cow::Borrowed(Selector::Css(css)) if !css.contains("::shadow") => {
                Some(Cow::Borrowed(css.as_str()))
            }
            Cow::Owned(Selector::Css(css)) if !css.contains("::shadow") => Some(Cow::Owned(css)),
            _ => None,
        }
    }
}

impl Serialize for StepChain {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(1 + self.rest.len()))?;
        seq.serialize_element(&self.first)?;
        for step in &self.rest {
            seq.serialize_element(step)?;
        }
        seq.end()
    }
}

/// Serializes `chain` directly between `prefix` and `suffix_parts` in a single buffer.
fn build_chain_script(
    chain: &impl Serialize,
    prefix: &str,
    suffix_parts: &[&str],
) -> Result<String, SeleniumBaseError> {
    let suffix_len: usize = suffix_parts.iter().map(|part| part.len()).sum();
    let mut bytes = Vec::with_capacity(prefix.len() + 128 + suffix_len);
    bytes.extend_from_slice(prefix.as_bytes());
    serde_json::to_writer(&mut bytes, chain)?;
    for part in suffix_parts {
        bytes.extend_from_slice(part.as_bytes());
    }
    String::from_utf8(bytes).map_err(|err| {
        SeleniumBaseError::new(
            crate::error::ErrorKind::CdpDriver("invalid UTF-8 script".to_owned()),
            err,
        )
    })
}

/// Serializes `chain` using either a plain CSS string fast path or the full step array.
fn build_selector_script(
    chain: &StepChain,
    encoding: ScriptEncoding,
    prefix: &str,
    suffix_parts: &[&str],
) -> Result<String, SeleniumBaseError> {
    if encoding == ScriptEncoding::SelectorOrChain
        && let Some(css) = chain.plain_css()
    {
        return build_chain_script(&css.as_ref(), prefix, suffix_parts);
    }
    build_chain_script(chain, prefix, suffix_parts)
}

/// Leaf locator bound to [`TabCore`] so expectations, resilient locators, and
/// `Locator` share logic without mutual cycles with `Page`.
#[derive(Debug, Clone)]
pub(crate) struct LocatorCore {
    tab: TabCore,
    chain: StepChain,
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
            if step.visible || step.nth.is_some() || step.last {
                f.write_str(" [")?;
                let mut wrote = false;
                if step.visible {
                    f.write_str("visible")?;
                    wrote = true;
                }
                if let Some(nth) = step.nth {
                    if wrote {
                        f.write_str(", ")?;
                    }
                    write!(f, "nth={nth}")?;
                    wrote = true;
                }
                if step.last {
                    if wrote {
                        f.write_str(", ")?;
                    }
                    f.write_str("last")?;
                }
                f.write_str("]")?;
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
            chain: StepChain::single(Step::new(selector)),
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
        change(next.chain.last_mut());
        next
    }

    fn mouse(&self) -> Mouse {
        Mouse::new(self.tab.clone())
    }

    fn keyboard(&self) -> Keyboard {
        Keyboard::new(self.tab.clone())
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

    async fn run_element(
        &self,
        body: &str,
        origin: FrameOrigin,
    ) -> Result<(Value, Point), SeleniumBaseError> {
        self.check_strict().await?;
        self.eval_script(
            "(() => { const el = __sbcdp.one(",
            &["); ", body, " })()"],
            || Err(SeleniumBaseError::element_not_found(self.to_string())),
            origin,
            ScriptEncoding::SelectorOrChain,
        )
        .await
    }

    /// Evaluates `body` with `el` bound to the first match, waiting up to
    /// `self.timeout` for the element to appear in one combined round trip on
    /// the common already-present path.
    pub(crate) async fn with_element_waiting(
        &self,
        body: &str,
    ) -> Result<Value, SeleniumBaseError> {
        let found = std::sync::Mutex::new(None);
        let reached = self
            .tab
            .poll(self.timeout, || {
                let found = &found;
                async move {
                    match self.with_element(body).await {
                        Ok(value) => {
                            *super::sync::locked(found) = Some(value);
                            Ok(true)
                        }
                        Err(error) if error.is_element_not_found() => Ok(false),
                        Err(error) => Err(error),
                    }
                }
            })
            .await?;
        if reached {
            Ok(crate::common::poison::into_inner(found).unwrap_or(Value::Null))
        } else {
            Err(SeleniumBaseError::element_not_found(self.to_string()))
        }
    }

    async fn eval_script(
        &self,
        prefix: &str,
        suffix_parts: &[&str],
        empty: impl FnOnce() -> Result<Value, SeleniumBaseError>,
        origin: FrameOrigin,
        encoding: ScriptEncoding,
    ) -> Result<(Value, Point), SeleniumBaseError> {
        let main_script = build_selector_script(&self.chain, encoding, prefix, suffix_parts)?;
        self.eval_prebuilt_script(&main_script, prefix, suffix_parts, empty, origin)
            .await
    }

    async fn eval_prebuilt_script(
        &self,
        main_script: &str,
        prefix: &str,
        suffix_parts: &[&str],
        empty: impl FnOnce() -> Result<Value, SeleniumBaseError>,
        origin: FrameOrigin,
    ) -> Result<(Value, Point), SeleniumBaseError> {
        match self
            .tab
            .eval_labelled_lazy(|| self.to_string(), main_script)
            .await
        {
            Err(error) if is_frames_request(&error) => {}
            other => return other.map(|value| (value, Point::default())),
        }
        let label = self.to_string();
        let mut gone = None;
        for _ in 0..FRAME_ATTEMPTS {
            match self.in_frame(&label, prefix, suffix_parts, origin).await {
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
        prefix: &str,
        suffix_parts: &[&str],
        origin: FrameOrigin,
    ) -> Result<Option<(Value, Point)>, SeleniumBaseError> {
        let Some(found) = self
            .locate(frames::main_scope(&self.tab), self.chain.to_vec(), 0)
            .await?
        else {
            return Ok(None);
        };
        let ran = async {
            if matches!(origin, FrameOrigin::Include) {
                frames::reveal_scope(&self.tab, &found.scope).await?;
            }
            let script = build_chain_script(&found.chain, prefix, suffix_parts)?;
            let value = frames::eval_in(&self.tab, &found.scope, label, &script).await?;
            let at = if matches!(origin, FrameOrigin::Include) && value.get("state").is_none() {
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
        let last = self.chain.last();
        let picked = last.nth.is_some() || last.last;
        if !self.strict || picked {
            return Ok(());
        }
        let count = self
            .count_in_frames(frames::main_scope(&self.tab), self.chain.to_vec(), 0)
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
            .eval_script(
                "__sbcdp.resolve(",
                &[").length"],
                || Ok(Value::from(0)),
                FrameOrigin::Skip,
                ScriptEncoding::SelectorOrChain,
            )
            .await?;
        Ok(count
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or_default())
    }

    pub(crate) async fn is_in_state(&self, state: State) -> Result<bool, SeleniumBaseError> {
        let (prefix, suffix, encoding) = match state {
            State::Present => (
                "__sbcdp.resolve(",
                ").length > 0",
                ScriptEncoding::SelectorOrChain,
            ),
            State::Absent => (
                "__sbcdp.resolve(",
                ").length === 0",
                ScriptEncoding::SelectorOrChain,
            ),
            State::Visible => (
                "__sbcdp.resolve(",
                ").some(__sbcdp.visible)",
                ScriptEncoding::ChainArray,
            ),
            State::Hidden => (
                "!__sbcdp.resolve(",
                ").some(__sbcdp.visible)",
                ScriptEncoding::ChainArray,
            ),
        };
        let none = matches!(state, State::Absent | State::Hidden);
        self.check_strict().await?;
        let (answer, _) = self
            .eval_script(
                prefix,
                &[suffix],
                || Ok(Value::Bool(none)),
                FrameOrigin::Skip,
                encoding,
            )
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

    const ACTIONABLE_PREFIX: &'static str = "(() => { const els = __sbcdp.resolve(";
    const ACTIONABLE_VISIBILITY_GUARD: &'static str = "); \
        if (els.length === 0) return { state: 'absent' }; \
        if (!(els.length === 1 ? __sbcdp.visible(els[0]) : Array.prototype.some.call(els, __sbcdp.visible))) return { state: 'hidden' }; ";
    const ACTIONABLE_CENTER_SUFFIX: &'static str = "); \
        if (els.length === 0) return { state: 'absent' }; \
        if (!(els.length === 1 ? __sbcdp.visible(els[0]) : Array.prototype.some.call(els, __sbcdp.visible))) return { state: 'hidden' }; \
        return __sbcdp.center(els[0]); \
    })()";

    /// Waits until the locator matches a visible element and executes `body`
    /// (with `el` bound to the first match) in a single `Runtime.evaluate`
    /// round trip on the common already-visible path.
    async fn with_actionable_element(&self, body: &str) -> Result<Value, SeleniumBaseError> {
        let suffix_parts = [
            Self::ACTIONABLE_VISIBILITY_GUARD,
            "const el = els[0]; ",
            body,
            " })()",
        ];
        let main_script = build_selector_script(
            &self.chain,
            ScriptEncoding::SelectorOrChain,
            Self::ACTIONABLE_PREFIX,
            &suffix_parts,
        )?;
        let outcome: std::sync::Mutex<Result<Value, ActionableMiss>> =
            std::sync::Mutex::new(Err(ActionableMiss::Absent));
        self.tab
            .poll(self.timeout, || {
                let outcome = &outcome;
                let main_script = main_script.as_str();
                async move {
                    self.check_strict().await?;
                    let (value, _) = self
                        .eval_prebuilt_script(
                            main_script,
                            Self::ACTIONABLE_PREFIX,
                            &suffix_parts,
                            || Ok(json!({ "state": "absent" })),
                            FrameOrigin::Skip,
                        )
                        .await?;
                    match value.get("state").and_then(Value::as_str) {
                        Some("hidden") => {
                            *super::sync::locked(outcome) = Err(ActionableMiss::Hidden);
                            Ok(false)
                        }
                        Some("absent") => {
                            *super::sync::locked(outcome) = Err(ActionableMiss::Absent);
                            Ok(false)
                        }
                        _ => {
                            *super::sync::locked(outcome) = Ok(value);
                            Ok(true)
                        }
                    }
                }
            })
            .await?;
        match crate::common::poison::into_inner(outcome) {
            Ok(value) => Ok(value),
            Err(ActionableMiss::Hidden) => Err(SeleniumBaseError::element_not_interactable(
                self.to_string(),
                format!("it was still not visible after {:?}", self.timeout),
            )),
            Err(ActionableMiss::Absent) => {
                Err(SeleniumBaseError::element_not_found(self.to_string()))
            }
        }
    }

    fn parse_actionable_probe(value: &Value, origin: Point) -> ActionableProbe {
        match value.get("state").and_then(Value::as_str) {
            Some("hidden") => ActionableProbe::Miss(ActionableMiss::Hidden),
            Some("absent") => ActionableProbe::Miss(ActionableMiss::Absent),
            _ => match (value["x"].as_f64(), value["y"].as_f64()) {
                (Some(x), Some(y)) => ActionableProbe::Ready(Point {
                    x: x + origin.x,
                    y: y + origin.y,
                }),
                _ => ActionableProbe::Miss(ActionableMiss::Absent),
            },
        }
    }

    async fn poll_actionable_center(
        &self,
    ) -> Result<Result<Point, ActionableMiss>, SeleniumBaseError> {
        let suffix_parts = [Self::ACTIONABLE_CENTER_SUFFIX];
        let main_script = build_selector_script(
            &self.chain,
            ScriptEncoding::SelectorOrChain,
            Self::ACTIONABLE_PREFIX,
            &suffix_parts,
        )?;
        let outcome = std::sync::Mutex::new(Err(ActionableMiss::Absent));
        self.tab
            .poll(self.timeout, || {
                let outcome = &outcome;
                let main_script = main_script.as_str();
                async move {
                    self.check_strict().await?;
                    let (value, origin) = self
                        .eval_prebuilt_script(
                            main_script,
                            Self::ACTIONABLE_PREFIX,
                            &suffix_parts,
                            || Ok(json!({ "state": "absent" })),
                            FrameOrigin::Include,
                        )
                        .await?;
                    match Self::parse_actionable_probe(&value, origin) {
                        ActionableProbe::Ready(point) => {
                            *super::sync::locked(outcome) = Ok(point);
                            Ok(true)
                        }
                        ActionableProbe::Miss(miss) => {
                            *super::sync::locked(outcome) = Err(miss);
                            Ok(false)
                        }
                    }
                }
            })
            .await?;
        Ok(crate::common::poison::into_inner(outcome))
    }

    pub(crate) async fn actionable_center(&self) -> Result<Point, SeleniumBaseError> {
        match self.poll_actionable_center().await? {
            Ok(point) => Ok(point),
            Err(ActionableMiss::Hidden) => Err(SeleniumBaseError::element_not_interactable(
                self.to_string(),
                format!("it was still not visible after {:?}", self.timeout),
            )),
            Err(ActionableMiss::Absent) => {
                Err(SeleniumBaseError::element_not_found(self.to_string()))
            }
        }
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
        let value = self
            .with_element_waiting("return __sbcdp.info(el);")
            .await?;
        Ok(parse_info(&value))
    }

    pub(crate) async fn infos(&self) -> Result<Vec<ElementInfo>, SeleniumBaseError> {
        let (value, _) = self
            .eval_script(
                "__sbcdp.resolve(",
                &[").map(__sbcdp.info)"],
                || Ok(Value::Array(Vec::new())),
                FrameOrigin::Skip,
                ScriptEncoding::ChainArray,
            )
            .await?;
        Ok(value
            .as_array()
            .map_or_default(|items| items.iter().map(parse_info).collect()))
    }

    pub(crate) async fn text(&self) -> Result<String, SeleniumBaseError> {
        let value = self
            .with_element_waiting("return __sbcdp.fieldText(el);")
            .await?;
        Ok(value.as_str().unwrap_or_default().to_owned())
    }

    pub(crate) async fn text_content(&self) -> Result<String, SeleniumBaseError> {
        let value = self
            .with_element_waiting("return el.textContent ?? '';")
            .await?;
        Ok(value.as_str().unwrap_or_default().to_owned())
    }

    pub(crate) async fn all_text_contents(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let (value, _) = self
            .eval_script(
                "__sbcdp.resolve(",
                &[r").map(el => el.textContent ?? '')"],
                || Ok(Value::Array(Vec::new())),
                FrameOrigin::Skip,
                ScriptEncoding::ChainArray,
            )
            .await?;
        Ok(value.as_array().map_or_default(|items| {
            items
                .iter()
                .map(|item| item.as_str().unwrap_or_default().to_owned())
                .collect()
        }))
    }

    pub(crate) async fn numeric_text(&self) -> Result<String, SeleniumBaseError> {
        let found = std::sync::Mutex::new(None::<String>);
        let saw_element = std::sync::atomic::AtomicBool::new(false);
        let reached = self
            .tab
            .poll(self.timeout, || {
                let found = &found;
                let saw_element = &saw_element;
                async move {
                    let value = match self.with_element("return __sbcdp.fieldText(el);").await {
                        Ok(value) => {
                            saw_element.store(true, std::sync::atomic::Ordering::Relaxed);
                            value
                        }
                        Err(error) if error.is_element_not_found() => return Ok(false),
                        Err(error) => return Err(error),
                    };
                    let trimmed = value.as_str().unwrap_or_default().trim();
                    if !trimmed.is_empty() && trimmed.parse::<f64>().is_ok_and(f64::is_finite) {
                        *super::sync::locked(found) = Some(trimmed.to_owned());
                        return Ok(true);
                    }
                    Ok(false)
                }
            })
            .await?;
        if !reached && !saw_element.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(SeleniumBaseError::element_not_found(self.to_string()));
        }
        Ok(crate::common::poison::into_inner(found).unwrap_or_default())
    }

    pub(crate) async fn highlight_if_visible(&self) -> Result<bool, SeleniumBaseError> {
        self.check_strict().await?;
        let (value, _) = self
            .eval_script(
                "(() => { const els = __sbcdp.resolve(",
                &[
                    "); if (!els.length || !__sbcdp.visible(els[0])) return false; \
                   __sbcdp.flash(els[0]); return true; })()",
                ],
                || Ok(Value::Bool(false)),
                FrameOrigin::Skip,
                ScriptEncoding::SelectorOrChain,
            )
            .await?;
        Ok(value == Value::Bool(true))
    }

    pub(crate) async fn html(&self) -> Result<String, SeleniumBaseError> {
        let value = self.with_element_waiting("return el.outerHTML;").await?;
        Ok(value.as_str().unwrap_or_default().to_owned())
    }

    pub(crate) async fn attribute(&self, name: &str) -> Result<Option<String>, SeleniumBaseError> {
        let name = serde_json::to_string(name)?;
        let value = self
            .with_element_waiting(&format!("return el.getAttribute({name});"))
            .await?;
        Ok(value.as_str().map(str::to_owned))
    }

    pub(crate) async fn bounding_box(&self) -> Result<Rect, SeleniumBaseError> {
        let rect = self
            .with_element_waiting("return __sbcdp.rectOf(el);")
            .await?;
        Ok(parse_rect(&rect))
    }

    pub(crate) async fn viewport_rect(&self) -> Result<Rect, SeleniumBaseError> {
        let rect = self
            .with_element_waiting(
                "const r = el.getBoundingClientRect(); \
                 return { x: r.left, y: r.top, width: r.width, height: r.height };",
            )
            .await?;
        Ok(parse_rect(&rect))
    }

    pub(crate) async fn is_visible(&self) -> Result<bool, SeleniumBaseError> {
        self.is_in_state(State::Visible).await
    }

    pub(crate) async fn exists(&self) -> Result<bool, SeleniumBaseError> {
        self.is_in_state(State::Present).await
    }

    pub(crate) async fn is_checked(&self) -> Result<bool, SeleniumBaseError> {
        Ok(self.with_element_waiting("return !!el.checked;").await? == Value::Bool(true))
    }

    pub(crate) async fn is_selected(&self) -> Result<bool, SeleniumBaseError> {
        Ok(self
            .with_element_waiting("return !!(el.selected || el.checked);")
            .await?
            == Value::Bool(true))
    }

    pub(crate) async fn is_enabled(&self) -> Result<bool, SeleniumBaseError> {
        Ok(self.with_element_waiting("return !el.disabled;").await? == Value::Bool(true))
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
                mouse.move_and_down(at, Button::Left).await?;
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
        self.with_actionable_element("__sbcdp.focus(el); return null;")
            .await?;
        Ok(())
    }

    pub(crate) async fn clear(&self) -> Result<(), SeleniumBaseError> {
        self.traced("clear", trace_no_detail, self.clear_step())
            .await
    }

    async fn clear_step(&self) -> Result<(), SeleniumBaseError> {
        self.with_actionable_element("__sbcdp.focus(el); __sbcdp.setValue(el, ''); return null;")
            .await?;
        Ok(())
    }

    pub(crate) async fn fill(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.traced("fill", trace_masked, async {
            if self.tab.append_dialog_text(text) {
                return Ok(());
            }
            let text = serde_json::to_string(text)?;
            self.with_actionable_element(&format!("__sbcdp.fillValue(el, {text}); return null;"))
                .await?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn send_keys(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.traced("send_keys", trace_masked, async {
            self.with_actionable_element("__sbcdp.focus(el); __sbcdp.caretToEnd(el); return null;")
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
            let value = serde_json::to_string(value)?;
            self.with_actionable_element(&format!(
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
            let (kind, wanted) = match by {
                SelectBy::Text(text) => ("text", text.to_owned()),
                SelectBy::Value(value) => ("value", value.to_owned()),
                SelectBy::Index(index) => ("index", index.to_string()),
            };
            let wanted = serde_json::to_string(&wanted)?;
            self.with_actionable_element(&format!(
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
            self.with_element_waiting(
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
            self.with_element_waiting(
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
        self.eval_script(
            "__sbcdp.resolve(",
            &[").forEach(e => e.setAttribute(", &name, ", ", &value, "))"],
            || Ok(Value::Null),
            FrameOrigin::Skip,
            ScriptEncoding::SelectorOrChain,
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn remove(&self) -> Result<(), SeleniumBaseError> {
        self.check_strict().await?;
        self.eval_script(
            "__sbcdp.resolve(",
            &[").forEach(e => e.remove())"],
            || Ok(Value::Null),
            FrameOrigin::Skip,
            ScriptEncoding::SelectorOrChain,
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn flash(&self) -> Result<(), SeleniumBaseError> {
        self.with_element_waiting("__sbcdp.flash(el); return null;")
            .await?;
        Ok(())
    }

    pub(crate) async fn flash_with(
        &self,
        color: &str,
        duration: Duration,
    ) -> Result<(), SeleniumBaseError> {
        let color = serde_json::to_string(color)?;
        let millis = duration.as_millis();
        self.with_element_waiting(&format!(
            "__sbcdp.flash(el, {color}, {millis}); return null;"
        ))
        .await?;
        Ok(())
    }

    pub(crate) async fn screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        let rect = parse_rect(
            &self
                .with_element_waiting(
                    "el.scrollIntoView({block:'center', inline:'center', behavior:'instant'}); \
                     return __sbcdp.rectOf(el);",
                )
                .await?,
        );
        let response = self
            .tab
            .execute(
                "Page.captureScreenshot",
                json!({
                    "format": "png",
                    "optimizeForSpeed": true,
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
        let point = match self.with_timeout(timeout).poll_actionable_center().await {
            Ok(Ok(point)) => point,
            Ok(Err(_)) => return Ok(false),
            Err(error) if error.is_element_not_found() || error.is_element_not_interactable() => {
                return Ok(false);
            }
            Err(error) => return Err(error),
        };
        self.traced("click", trace_no_detail, self.mouse().click(point))
            .await?;
        Ok(true)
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
        let payload = self
            .with_element_waiting("return __sbcdp.urlsOf(el);")
            .await?;
        let base = payload["base"]
            .as_str()
            .and_then(|raw| url::Url::parse(raw).ok());
        let mut seen = std::collections::BTreeSet::new();
        let mut urls = Vec::new();
        for raw in payload["raw"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let Some(url) = absolute_url(raw, base.as_ref()) else {
                continue;
            };
            if seen.insert(url.clone()) {
                urls.push(url);
            }
        }
        Ok(urls)
    }
}

fn parse_rect(rect: &Value) -> Rect {
    Rect {
        x: rect["x"].as_f64().unwrap_or_default(),
        y: rect["y"].as_f64().unwrap_or_default(),
        width: rect["width"].as_f64().unwrap_or_default(),
        height: rect["height"].as_f64().unwrap_or_default(),
    }
}

fn parse_info(value: &Value) -> ElementInfo {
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
        rect: parse_rect(&value["rect"]),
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

#[cfg(test)]
mod actionable_center_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use serde_json::{Value, json};

    use crate::error::ErrorKind;
    use crate::sb_cdp::browser::Browser;
    use crate::sb_cdp::mock::MockCtrl;
    use crate::sb_cdp::page::Page;

    fn value(v: &Value) -> Value {
        json!({ "result": { "value": v } })
    }

    fn exception(description: &str) -> Value {
        json!({ "exceptionDetails": { "exception": { "description": description } } })
    }

    fn quick_page() -> (Page, MockCtrl) {
        let (browser, mock) = Browser::new_mocked();
        let page = Page::new(
            browser,
            Arc::from("T1"),
            Arc::from("S1"),
            Duration::from_millis(120),
        );
        (page, mock)
    }

    fn script_visible_element(mock: &MockCtrl, x: f64, y: f64) {
        mock.on("Runtime.evaluate", move |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            if expr.contains("__sbcdp.search(") {
                return Ok(value(&json!(1)));
            }
            if expr.contains("__sbcdp.center(") {
                return Ok(value(&json!({ "x": x, "y": y, "covered": false })));
            }
            Ok(value(&Value::Null))
        });
    }

    #[tokio::test]
    async fn locator_actions_evaluate_visibility_and_center_in_one_cdp_call() {
        let (page, mock) = quick_page();
        script_visible_element(&mock, 120.0, 80.0);

        let eval_count = || mock.calls_to("Runtime.evaluate").len();

        let before = eval_count();
        page.locator("host::shadow button")
            .click()
            .await
            .expect("shadow click");
        assert_eq!(eval_count() - before, 1, "click uses 1 Runtime.evaluate");
        let expr = mock
            .calls_to("Runtime.evaluate")
            .pop()
            .expect("eval recorded")
            .params["expression"]
            .as_str()
            .expect("expression string")
            .to_owned();
        assert!(expr.contains("__sbcdp.resolve("), "{expr}");
        assert!(expr.contains("__sbcdp.visible"), "{expr}");
        assert!(expr.contains("__sbcdp.center("), "{expr}");
        assert!(expr.contains("host::shadow button"), "{expr}");

        let before = eval_count();
        page.locator("#btn")
            .double_click()
            .await
            .expect("double_click");
        assert_eq!(
            eval_count() - before,
            1,
            "double_click uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        page.locator("#btn")
            .right_click()
            .await
            .expect("right_click");
        assert_eq!(
            eval_count() - before,
            1,
            "right_click uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        page.locator("#btn").hover().await.expect("hover");
        assert_eq!(eval_count() - before, 1, "hover uses 1 Runtime.evaluate");

        let before = eval_count();
        page.locator("#btn")
            .click_and_hold(Duration::from_millis(1))
            .await
            .expect("click_and_hold");
        assert_eq!(
            eval_count() - before,
            1,
            "click_and_hold uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        assert!(
            page.locator("#btn")
                .click_if_visible()
                .await
                .expect("click_if_visible")
        );
        assert_eq!(
            eval_count() - before,
            1,
            "click_if_visible drops from 3 to 1 Runtime.evaluate"
        );

        let before = eval_count();
        page.locator("#src")
            .drag_to(&page.locator("#dst"))
            .await
            .expect("drag_to");
        assert_eq!(
            eval_count() - before,
            2,
            "drag_to uses 1 Runtime.evaluate per locator"
        );

        let before = eval_count();
        page.locator("#only")
            .strict()
            .click()
            .await
            .expect("strict click");
        assert_eq!(
            eval_count() - before,
            3,
            "strict click uses 1 search + 1 blockedSteps + 1 combined eval (down from 6)"
        );
    }

    #[tokio::test]
    async fn hidden_absent_detached_and_offscreen_transitions_preserve_errors() {
        // Hidden element times out as ElementNotInteractable with no extra fallback eval.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(value(&json!({ "state": "hidden" })))
        });
        let error = page
            .locator("#hidden")
            .with_timeout(Duration::ZERO)
            .click()
            .await
            .expect_err("hidden fails");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotInteractable { .. }),
            "unexpected error: {error}"
        );
        assert_eq!(
            mock.calls_to("Runtime.evaluate").len(),
            1,
            "timeout classifies hidden without an extra State::Present call"
        );

        // Absent element times out as ElementNotFound with no extra fallback eval.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(value(&json!({ "state": "absent" })))
        });
        let error = page
            .locator("#missing")
            .with_timeout(Duration::ZERO)
            .click()
            .await
            .expect_err("absent fails");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotFound { selector, .. } if selector == "#missing"),
            "unexpected error: {error}"
        );
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);

        // Element hidden on first poll, then detached on second poll, reports ElementNotFound.
        let (page, mock) = quick_page();
        let step = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&step);
        mock.on("Runtime.evaluate", move |_| {
            let state = if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                "hidden"
            } else {
                "absent"
            };
            Ok(value(&json!({ "state": state })))
        });
        let error = page
            .locator("#detached")
            .with_timeout(Duration::from_millis(80))
            .click()
            .await
            .expect_err("detached fails");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotFound { .. }),
            "unexpected error: {error}"
        );

        // Element hidden/offscreen then becomes visible on poll 3 -> 3 total evals, not 4.
        let (page, mock) = quick_page();
        let step = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&step);
        mock.on("Runtime.evaluate", move |_| {
            let n = counter.fetch_add(1, Ordering::SeqCst);
            if n < 2 {
                Ok(value(&json!({ "state": "hidden" })))
            } else {
                Ok(value(&json!({ "x": 42.0, "y": 84.0, "covered": false })))
            }
        });
        page.locator("#offscreen")
            .with_timeout(Duration::from_secs(2))
            .click()
            .await
            .expect("succeeds once visible");
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 3);
        let pressed = mock
            .calls_to("Input.dispatchMouseEvent")
            .into_iter()
            .find(|c| c.params["type"] == "mousePressed")
            .expect("mousePressed sent");
        assert_eq!(pressed.params["x"], json!(42.0));
        assert_eq!(pressed.params["y"], json!(84.0));
    }

    #[tokio::test]
    async fn zero_size_nav_race_invalid_selector_and_click_if_visible_edge_cases() {
        // Zero-size after scrollIntoView fails immediately without polling.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(exception(
                "Error: sbcdp:not-interactable:the element has no size",
            ))
        });
        let error = page
            .locator("#collapsed")
            .with_timeout(Duration::from_secs(2))
            .click()
            .await
            .expect_err("zero-size fails");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotInteractable { reason, .. } if reason.contains("no size")),
            "unexpected error: {error}"
        );
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);

        // click_if_visible suppresses zero-size / hidden / absent in 1 eval with no clicks.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(exception(
                "Error: sbcdp:not-interactable:the element has no size",
            ))
        });
        assert!(
            !page
                .locator("#collapsed")
                .click_if_visible()
                .await
                .expect("zero-size returns false")
        );
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);
        assert_eq!(mock.calls_to("Input.dispatchMouseEvent").len(), 0);

        // Navigation race retries cleanly and succeeds on the next probe.
        let (page, mock) = quick_page();
        let step = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&step);
        mock.on("Runtime.evaluate", move |_| {
            if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(exception("Error: Execution context was destroyed."))
            } else {
                Ok(value(&json!({ "x": 15.0, "y": 25.0, "covered": false })))
            }
        });
        page.locator("#nav")
            .with_timeout(Duration::from_secs(2))
            .hover()
            .await
            .expect("recovers after navigation race");
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 2);

        // Invalid selector fails immediately in 1 eval.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(exception("SyntaxError: 'div[' is not a valid selector."))
        });
        let error = page
            .locator("div[")
            .with_timeout(Duration::from_secs(2))
            .click()
            .await
            .expect_err("invalid selector fails");
        assert!(matches!(error.kind(), ErrorKind::InvalidSelector(_)));
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);
    }

    fn script_cross_origin_frame(mock: &MockCtrl, center_reply: Value) {
        mock.on("Runtime.evaluate", move |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            if expr.contains("__sbcdp.blockedSteps(") {
                return Ok(value(&json!([1])));
            }
            if expr.contains("__sbcdp.blockedFrame(") {
                return Ok(json!({ "result": { "objectId": "frame-obj" } }));
            }
            if expr.contains("iframe#f") {
                return Ok(exception("Error: sbcdp:frames"));
            }
            if expr.contains("__sbcdp.center(") {
                return Ok(value(&center_reply));
            }
            Ok(value(&json!(1)))
        });
        mock.reply("DOM.describeNode", json!({ "node": { "frameId": "F2" } }));
        mock.reply(
            "Page.createIsolatedWorld",
            json!({ "executionContextId": 9 }),
        );
        mock.on("Runtime.callFunctionOn", |params| {
            let func = params["functionDeclaration"].as_str().unwrap_or_default();
            Ok(if func.contains("frameOrigin") {
                value(&json!({ "x": 30.0, "y": 100.0 }))
            } else {
                json!({})
            })
        });
    }

    #[tokio::test]
    async fn cross_origin_iframe_enters_frame_once_for_actionable_center() {
        let (page, mock) = quick_page();
        script_cross_origin_frame(&mock, json!({ "x": 12.0, "y": 18.0, "covered": false }));

        page.locator("iframe#f")
            .locator("#b")
            .click()
            .await
            .expect("iframe click");

        assert_eq!(
            mock.calls_to("Page.createIsolatedWorld").len(),
            1,
            "frame is entered once instead of twice"
        );
        assert_eq!(mock.calls_to("DOM.describeNode").len(), 1);
        assert_eq!(mock.calls_to("Runtime.releaseObject").len(), 1);
        let pressed = mock
            .calls_to("Input.dispatchMouseEvent")
            .into_iter()
            .find(|c| c.params["type"] == "mousePressed")
            .expect("mousePressed");
        assert_eq!(pressed.params["x"], json!(42.0));
        assert_eq!(pressed.params["y"], json!(118.0));
    }

    #[tokio::test]
    async fn hidden_element_in_iframe_skips_scope_origin_and_clicks() {
        let (page, mock) = quick_page();
        script_cross_origin_frame(&mock, json!({ "state": "hidden" }));

        let error = page
            .locator("iframe#f")
            .locator("#hidden")
            .with_timeout(Duration::ZERO)
            .click()
            .await
            .expect_err("hidden in frame fails");
        assert!(matches!(
            error.kind(),
            ErrorKind::ElementNotInteractable { .. }
        ));
        let origin_calls = mock
            .calls_to("Runtime.callFunctionOn")
            .into_iter()
            .filter(|c| {
                c.params["functionDeclaration"]
                    .as_str()
                    .is_some_and(|f| f.contains("frameOrigin"))
            })
            .count();
        assert_eq!(origin_calls, 0, "hidden probe skips scope_origin");
    }

    #[tokio::test]
    async fn plain_css_count_and_single_eval_reads_avoid_extra_round_trips() {
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            if expr.contains("__sbcdp.fieldText(") {
                return Ok(value(&json!("hello")));
            }
            if expr.contains("el.outerHTML") {
                return Ok(value(&json!("<p>hello</p>")));
            }
            if expr.contains("el.getAttribute(") {
                return Ok(value(&json!("val")));
            }
            if expr.contains("el.checked") || expr.contains("!el.disabled") {
                return Ok(value(&json!(true)));
            }
            if expr.ends_with(".length") {
                return Ok(value(&json!(1)));
            }
            Ok(value(&Value::Null))
        });

        let eval_count = || mock.calls_to("Runtime.evaluate").len();

        let before = eval_count();
        assert_eq!(page.locator("#btn").count().await.expect("count"), 1);
        assert_eq!(eval_count() - before, 1, "count uses 1 Runtime.evaluate");
        let count_expr = mock
            .calls_to("Runtime.evaluate")
            .pop()
            .expect("count eval")
            .params["expression"]
            .as_str()
            .expect("count expr")
            .to_owned();
        assert_eq!(
            count_expr, r##"__sbcdp.resolve("#btn").length"##,
            "plain CSS count uses direct string fast path"
        );

        let before = eval_count();
        assert_eq!(page.locator("#para").text().await.expect("text"), "hello");
        assert_eq!(eval_count() - before, 1, "text uses 1 Runtime.evaluate");

        let before = eval_count();
        assert_eq!(
            page.locator("#para").html().await.expect("html"),
            "<p>hello</p>"
        );
        assert_eq!(eval_count() - before, 1, "html uses 1 Runtime.evaluate");

        let before = eval_count();
        assert_eq!(
            page.locator("#para")
                .attribute("data-k")
                .await
                .expect("attribute")
                .as_deref(),
            Some("val")
        );
        assert_eq!(
            eval_count() - before,
            1,
            "attribute uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        assert!(page.locator("#chk").is_checked().await.expect("is_checked"));
        assert_eq!(
            eval_count() - before,
            1,
            "is_checked uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        assert!(page.locator("#btn").is_enabled().await.expect("is_enabled"));
        assert_eq!(
            eval_count() - before,
            1,
            "is_enabled uses 1 Runtime.evaluate"
        );
    }

    #[tokio::test]
    async fn single_eval_inputs_combine_actionability_and_dom_work() {
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| Ok(value(&Value::Null)));

        let eval_count = || mock.calls_to("Runtime.evaluate").len();

        let before = eval_count();
        page.locator("#field")
            .fill("hello world")
            .await
            .expect("fill");
        assert_eq!(
            eval_count() - before,
            1,
            "fill combines wait_actionable + focus + fillValue into 1 Runtime.evaluate"
        );
        assert!(
            mock.calls_to("Input.insertText").is_empty(),
            "fill must not issue a separate Input.insertText round trip"
        );

        let before = eval_count();
        page.locator("#field").clear().await.expect("clear");
        assert_eq!(eval_count() - before, 1, "clear uses 1 Runtime.evaluate");

        let before = eval_count();
        page.locator("#field")
            .set_value("abc")
            .await
            .expect("set_value");
        assert_eq!(
            eval_count() - before,
            1,
            "set_value uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        page.locator("#field")
            .send_keys("x")
            .await
            .expect("send_keys");
        assert_eq!(
            eval_count() - before,
            1,
            "send_keys combines wait_actionable + focus + caretToEnd into 1 Runtime.evaluate"
        );
    }

    #[tokio::test]
    async fn fill_uses_single_runtime_evaluate_and_no_insert_text() {
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| Ok(value(&Value::Null)));
        page.locator("#email").fill("a@b.c").await.expect("fill");
        let evals = mock.calls_to("Runtime.evaluate");
        assert_eq!(evals.len(), 1);
        let expr = evals[0].params["expression"].as_str().unwrap_or_default();
        assert!(expr.contains("__sbcdp.fillValue(el, \"a@b.c\")"), "{expr}");
        assert_eq!(mock.calls_to("Input.insertText"), Vec::new());

        let prompt = json!({ "type": "prompt", "message": "Name?" });
        page.core()
            .record_open_dialog(crate::sb_cdp::types::PendingDialog::from_event(&prompt));
        page.locator("#email").fill("Ada").await.expect("dialog");
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);
        assert_eq!(mock.calls_to("Input.insertText"), Vec::new());
        assert_eq!(
            page.core()
                .take_open_dialog()
                .expect("take open dialog should succeed")
                .typed
                .as_deref(),
            Some("Ada")
        );
    }

    #[tokio::test]
    async fn rect_urls_and_screenshot_avoid_full_element_info_and_extra_evals() {
        let (page, mock) = quick_page();
        mock.reply("Page.captureScreenshot", json!({ "data": "AAAA" }));
        mock.on("Runtime.evaluate", |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            assert!(
                !expr.contains("__sbcdp.info("),
                "bounding_box/screenshot/urls must not serialize full __sbcdp.info: {expr}"
            );
            if expr.contains("__sbcdp.rectOf(") {
                return Ok(value(&json!({
                    "x": 10.0, "y": 20.0, "width": 80.0, "height": 30.0
                })));
            }
            if expr.contains("__sbcdp.urlsOf(") {
                return Ok(value(&json!({
                    "base": "https://example.com/",
                    "raw": ["/docs", "/docs", "#frag"]
                })));
            }
            if expr.contains("__sbcdp.flash(") {
                return Ok(value(&json!(true)));
            }
            Ok(value(&Value::Null))
        });

        let eval_count = || mock.calls_to("Runtime.evaluate").len();

        let before = eval_count();
        let rect = page
            .locator("#box")
            .bounding_box()
            .await
            .expect("bounding_box");
        assert_eq!(
            eval_count() - before,
            1,
            "bounding_box uses 1 Runtime.evaluate"
        );
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (10.0, 20.0, 80.0, 30.0)
        );

        let before = eval_count();
        let png = page.locator("#box").screenshot().await.expect("screenshot");
        assert_eq!(
            eval_count() - before,
            1,
            "screenshot combines scrollIntoView + rectOf into 1 Runtime.evaluate"
        );
        assert_eq!(png, [0, 0, 0]);

        let before = eval_count();
        let urls = page.locator("body").urls().await.expect("urls");
        assert_eq!(eval_count() - before, 1, "urls uses 1 Runtime.evaluate");
        assert_eq!(urls, vec!["https://example.com/docs"]);

        let before = eval_count();
        assert!(
            page.locator("#box")
                .highlight_if_visible()
                .await
                .expect("highlight_if_visible")
        );
        assert_eq!(
            eval_count() - before,
            1,
            "highlight_if_visible combines visibility check + flash into 1 Runtime.evaluate"
        );
    }
}

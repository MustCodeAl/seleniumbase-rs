//! JavaScript rendering, escaping, planning, and standalone export for website tours.

use std::fmt::Write as _;
use std::time::Duration;

use super::assets::{
    BOOTSTRAP_CSS, BOOTSTRAP_FOOTER_EXPORT, BOOTSTRAP_FOOTER_PLAY, BOOTSTRAP_HEADER, BOOTSTRAP_JS,
    BOOTSTRAP_STYLE, DRIVERJS_CSS, DRIVERJS_FOOTER, DRIVERJS_HEADER, DRIVERJS_JS, DRIVERJS_STYLE,
    EXPORT_INJECTORS, HOPSCOTCH_CSS, HOPSCOTCH_FOOTER, HOPSCOTCH_HEADER, HOPSCOTCH_JS,
    HOPSCOTCH_STYLE, INTROJS_CSS, INTROJS_FOOTER, INTROJS_HEADER, INTROJS_JS, Library,
    SHEPHERD_CSS, SHEPHERD_FOOTER, SHEPHERD_HEADER, SHEPHERD_JS, SHEPHERD_STYLE, TETHER_JS,
};
use super::types::{IntroJsColors, ShepherdTheme, TourStep, TourTheme};
use super::{MIN_BOOTSTRAP_INTERVAL, MIN_INTERVAL};
use crate::common::html_escape;
use crate::error::SeleniumBaseError;

/// Whether `bytes` begins with an HTML `<script>` close tag or comment opener.
fn starts_with_script_close_or_comment(bytes: &[u8]) -> bool {
    bytes.starts_with(b"<!--") || (bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"</script"))
}

/// `text` as a JavaScript string in single quotes, safe inside inline `<script>`
/// elements too.
pub(super) fn js_single(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    let bytes = text.as_bytes();
    for (i, c) in text.char_indices() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '\'' => quoted.push_str("\\'"),
            '\0' => quoted.push_str("\\u0000"),
            '\x08' => quoted.push_str("\\b"),
            '\t' => quoted.push_str("\\t"),
            '\n' => quoted.push_str("\\n"),
            '\x0c' => quoted.push_str("\\f"),
            '\r' => quoted.push_str("\\r"),
            '\u{2028}' => quoted.push_str("\\u2028"),
            '\u{2029}' => quoted.push_str("\\u2029"),
            c if (c as u32) < 0x20 || c == '\x7f' => {
                let _ = write!(quoted, "\\u{:04x}", c as u32);
            }
            '<' if starts_with_script_close_or_comment(&bytes[i..]) => {
                quoted.push_str("\\u003c");
            }
            other => quoted.push(other),
        }
    }
    quoted.push('\'');
    quoted
}

/// `text` as a JavaScript string in double quotes (a JSON string), safe inside
/// inline `<script>` elements too.
fn js_double(text: &str) -> String {
    serde_json::Value::String(text.to_owned())
        .to_string()
        // JSON leaves `<` and ES5 line terminators raw; escape them so a tour
        // URL or snippet cannot close `<script>` or break a JS string literal.
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// A tour: a library and the steps it shows.
#[derive(Clone, Debug, Default)]
pub struct Tour {
    theme: TourTheme,
    steps: Vec<TourStep>,
}

/// What it takes to start a tour and see it through.
pub(crate) struct TourPlan {
    pub library: Library,
    /// The script that starts the tour, with the keys that go with it.
    pub script: String,
    /// The style sheet of the library's backdrop.
    pub style: String,
    /// The selector of the first step, when the page has to have it.
    pub first_selector: Option<String>,
    /// The time between steps of a tour the player moves on, if it autoplays.
    pub autoplay: Option<Duration>,
}

impl Tour {
    /// A tour shown with `theme` and without steps.
    #[must_use]
    pub fn new(theme: impl Into<TourTheme>) -> Self {
        Self {
            theme: theme.into(),
            steps: Vec::new(),
        }
    }

    /// The theme the tour was made with.
    #[must_use]
    pub fn theme(&self) -> TourTheme {
        self.theme
    }

    /// The steps, in the order they are shown.
    #[must_use]
    pub fn steps(&self) -> &[TourStep] {
        &self.steps
    }

    /// Adds a step at the end.
    pub fn add_step(&mut self, step: TourStep) {
        self.steps.push(step);
    }

    pub(crate) fn library(&self) -> Library {
        match self.theme {
            TourTheme::Bootstrap => Library::Bootstrap,
            TourTheme::DriverJs => Library::DriverJs,
            TourTheme::Hopscotch => Library::Hopscotch,
            TourTheme::IntroJs => Library::IntroJs,
            TourTheme::Shepherd(_) => Library::Shepherd,
        }
    }

    /// The script that creates the tour and adds its steps, without starting
    /// it. `interval` is the time Bootstrap Tour shows a step that has no
    /// duration of its own.
    fn steps_script(&self, name: &str, interval: Option<Duration>) -> String {
        let library = self.library();
        let mut out = match (library, self.theme) {
            (Library::Shepherd, TourTheme::Shepherd(theme)) => {
                SHEPHERD_HEADER.replace("@CLASSES@", &js_single(theme.css_class()))
            }
            (Library::Bootstrap, _) => BOOTSTRAP_HEADER.to_owned(),
            (Library::DriverJs, _) => DRIVERJS_HEADER.to_owned(),
            (Library::Hopscotch, _) => HOPSCOTCH_HEADER.to_owned(),
            (_, _) => INTROJS_HEADER.to_owned(),
        };
        for (index, step) in self.steps.iter().enumerate() {
            let selector = step.selector_or_html();
            let alignment = step
                .alignment
                .unwrap_or_else(|| library.default_alignment())
                .as_str();
            let title = step.title.as_deref().unwrap_or_default();
            let message = step.message.as_str();
            let rendered = match library {
                Library::Shepherd => self.shepherd_step(name, index, step, selector, alignment),
                Library::Bootstrap => bootstrap_step(step, selector, alignment, interval),
                Library::DriverJs => driverjs_step(title, message, selector, alignment),
                Library::Hopscotch => hopscotch_step(title, message, selector, alignment),
                Library::IntroJs => introjs_step(title, message, selector, alignment),
            };
            out.push_str(&rendered);
        }
        out
    }

    fn shepherd_step(
        &self,
        name: &str,
        index: usize,
        step: &TourStep,
        selector: &str,
        alignment: &str,
    ) -> String {
        let base = match self.theme {
            TourTheme::Shepherd(theme) => theme,
            _ => ShepherdTheme::default(),
        };
        let mut classes = step.theme.unwrap_or(base).css_class().to_owned();
        if selector == "html" {
            classes.push_str(" shepherd-orphan");
        }
        let buttons = if index == 0 {
            "firstStepButtons"
        } else {
            "midTourButtons"
        };
        format!(
            "tour.addStep({name}, {{\n    title: {title},\n    classes: {classes},\n    \
             text: {text},\n    attachTo: {{element: {element}, on: '{alignment}'}},\n    \
             buttons: {buttons},\n    advanceOn: '.docs-link click'\n}});\n",
            name = js_single(name),
            title = js_single(&html_escape(step.title.as_deref().unwrap_or_default())),
            classes = js_single(&classes),
            text = js_single(&step.message),
            element = js_single(selector),
        )
    }

    /// Everything the player needs to start the tour called `name` and see it
    /// through. `interval` is the time between steps of an autoplaying tour.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a tour without steps.
    pub(crate) fn plan(
        &self,
        name: &str,
        interval: Option<Duration>,
        colors: &IntroJsColors,
    ) -> Result<TourPlan, SeleniumBaseError> {
        if self.steps.is_empty() {
            return Err(SeleniumBaseError::invalid_config(format!(
                "Tour {{{name}}} has no steps! Add one with add_tour_step first."
            )));
        }
        let library = self.library();
        let interval = interval.filter(|interval| !interval.is_zero());
        let (bootstrap_interval, autoplay) = if library.times_its_own_steps() {
            (interval.map(|i| i.max(MIN_BOOTSTRAP_INTERVAL)), None)
        } else {
            (None, interval.map(|i| i.max(MIN_INTERVAL)))
        };
        let mut script = self.steps_script(name, bootstrap_interval);
        script.push_str(footer(library, TourFooterMode::PlayNow));
        if let Some(keys) = library.keys_script() {
            script.push_str(keys);
        }
        let style = match library {
            Library::Bootstrap => BOOTSTRAP_STYLE.to_owned(),
            Library::DriverJs => DRIVERJS_STYLE.to_owned(),
            Library::Hopscotch => HOPSCOTCH_STYLE.to_owned(),
            Library::Shepherd => SHEPHERD_STYLE.to_owned(),
            Library::IntroJs => colors.style(),
        };
        let first_selector = self
            .steps
            .first()
            .map(TourStep::selector_or_html)
            .filter(|selector| *selector != "html")
            .map(ToOwned::to_owned);
        Ok(TourPlan {
            library,
            script,
            style,
            first_selector,
            autoplay,
        })
    }

    /// A JavaScript file that plays the tour in any page: it loads the page
    /// `url` if the browser is not there, loads the library, and shows the
    /// tour. Pasted into a browser's console, it plays the tour outside of a
    /// test.
    pub(crate) fn export_script(&self, name: &str, url: &str, colors: &IntroJsColors) -> String {
        let library = self.library();
        let url = js_double(url);
        let mut out = format!(
            "////////  Load Tour Start Page (if not there now)  ////////\n\n\
             if (window.location.href != {url}) {{\n    window.location.href={url};\n}}\n\n\
             ////////  Resources  ////////\n\n{EXPORT_INJECTORS}"
        );
        let style = |css: &str| format!("injectStyle({});\n", js_double(&css.replace('\n', "")));
        let css = |url: &str| format!("injectCSS({});\n", js_double(url));
        let js = |url: &str| format!("injectJS({});\n", js_double(url));
        match library {
            Library::Bootstrap => {
                out.push_str(&js(crate::sb_cdp::messenger::JQUERY_URL));
                out.push_str(
                    "\nfunction loadResources() { if ( typeof jQuery !== \"undefined\" ) {\n",
                );
                out.push_str(&css(BOOTSTRAP_CSS));
                out.push_str(&style(BOOTSTRAP_STYLE));
                out.push_str(&js(BOOTSTRAP_JS));
                out.push_str(
                    "} else { window.setTimeout(\"loadResources();\",100); } }\nloadResources()",
                );
            }
            Library::DriverJs => {
                out.push_str(&css(DRIVERJS_CSS));
                out.push_str(&style(DRIVERJS_STYLE));
                out.push_str(&js(DRIVERJS_JS));
            }
            Library::Hopscotch => {
                out.push_str(&css(HOPSCOTCH_CSS));
                out.push_str(&style(HOPSCOTCH_STYLE));
                out.push_str(&js(HOPSCOTCH_JS));
            }
            Library::IntroJs => {
                out.push_str(&css(INTROJS_CSS));
                out.push_str(&style(&colors.style()));
                out.push_str(&js(INTROJS_JS));
            }
            Library::Shepherd => {
                out.push_str(&js(TETHER_JS));
                out.push_str(
                    "\nfunction loadResources() { if ( typeof Tether !== \"undefined\" ) {\n",
                );
                for sheet in SHEPHERD_CSS {
                    out.push_str(&css(sheet));
                }
                out.push_str(&style(SHEPHERD_STYLE));
                out.push_str(&js(SHEPHERD_JS));
                out.push_str(
                    "} else { window.setTimeout(\"loadResources();\",100); } }\nloadResources()",
                );
            }
        }
        out.push_str("\n\n////////  Tour Code  ////////\n\n");
        let _ = writeln!(
            out,
            "function loadTour() {{ if ( typeof {} !== \"undefined\" ) {{",
            library.global()
        );
        out.push_str(&self.steps_script(name, None));
        out.push_str(footer(library, TourFooterMode::ExportOnly));
        out.push_str("\n} else { window.setTimeout(\"loadTour();\",100); } }\nloadTour()\n");
        out
    }
}

#[derive(Clone, Copy)]
enum TourFooterMode {
    ExportOnly,
    PlayNow,
}

/// What ends the script of a tour: the end of the list of steps and the start.
fn footer(library: Library, mode: TourFooterMode) -> &'static str {
    let play = matches!(mode, TourFooterMode::PlayNow);
    match library {
        Library::Shepherd => SHEPHERD_FOOTER,
        Library::Bootstrap if play => BOOTSTRAP_FOOTER_PLAY,
        Library::Bootstrap => BOOTSTRAP_FOOTER_EXPORT,
        Library::DriverJs => DRIVERJS_FOOTER,
        Library::Hopscotch => HOPSCOTCH_FOOTER,
        // The exported script ends with the call of `startIntro`, inside the
        // function that waits for IntroJS.
        Library::IntroJs => INTROJS_FOOTER,
    }
}

/// `selector` as Bootstrap Tour is given it: jQuery's `:first` is added so that
/// only the first match is used.
fn first_match_only(selector: &str) -> String {
    let last = selector.rsplit(' ').next().unwrap_or(selector);
    if last.contains(":first") {
        selector.to_owned()
    } else {
        format!("{selector}:first")
    }
}

fn bootstrap_step(
    step: &TourStep,
    selector: &str,
    alignment: &str,
    interval: Option<Duration>,
) -> String {
    let element = if selector == "html" {
        String::new()
    } else {
        format!("    element: {},\n", js_single(&first_match_only(selector)))
    };
    let duration = step
        .duration
        .filter(|duration| !duration.is_zero())
        .or(interval)
        .map_or(0, |duration| duration.as_millis());
    let backdrop = if selector == "html" { "false" } else { "true" };
    format!(
        "{{\n{element}    title: {title},\n    content: {content},\n    orphan: true,\n    \
         autoscroll: true,\n    backdrop: {backdrop},\n    placement: '{alignment}',\n    \
         smartPlacement: true,\n    duration: {duration},\n    }},\n",
        title = js_single(&html_escape(step.title.as_deref().unwrap_or_default())),
        content = js_single(&step.message),
    )
}

fn driverjs_step(title: &str, message: &str, selector: &str, alignment: &str) -> String {
    let message = format!("<font size=\"3\" color=\"#33477B\"><b>{message}</b></font>");
    // Without a title the message becomes the title and the description is
    // empty.
    let (title, description) = if title.is_empty() {
        (message, String::new())
    } else {
        (html_escape(title), message)
    };
    let (selector, animate, position) = if matches!(selector, "html" | "body") {
        ("body", "false", "mid-center")
    } else {
        (selector, "true", alignment)
    };
    format!(
        "{{\n    element: {selector},\n    animate: {animate},\n    popover: {{\n      \
         className: 'popover-class',\n      title: {title},\n      description: {description},\n      \
         position: '{position}',\n    }}\n    }},\n",
        selector = js_single(selector),
        title = js_single(&title),
        description = js_single(&description),
    )
}

fn hopscotch_step(title: &str, message: &str, selector: &str, alignment: &str) -> String {
    let (target, alignment, arrow_offset) = if selector == "html" {
        ("head", "bottom", "    arrowOffset: '200',\n")
    } else {
        (selector, alignment, "")
    };
    format!(
        "{{\n    target: {target},\n    title: {title},\n    content: {content},\n{arrow_offset}    \
         showPrevButton: 'true',\n    scrollDuration: '550',\n    placement: '{alignment}'}},\n",
        target = js_single(target),
        title = js_single(&html_escape(title)),
        content = js_single(message),
    )
}

fn introjs_step(title: &str, message: &str, selector: &str, alignment: &str) -> String {
    let element = if selector == "html" {
        String::new()
    } else {
        format!("element: {},\n", js_single(selector))
    };
    let message = if title.is_empty() {
        message.to_owned()
    } else {
        let title = html_escape(title);
        format!("<center><b>{title}</b></center><hr>{message}")
    };
    let message = format!("<font size=\"3\" color=\"#33477B\">{message}</font>");
    format!(
        "{{{element}intro: {intro},\nposition: '{alignment}'}},\n",
        intro = js_single(&message),
    )
}

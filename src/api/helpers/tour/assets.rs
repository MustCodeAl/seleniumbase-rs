//! CDN asset tables, stylesheets, templates, and per-library probe/control scripts.

use super::types::TourAlignment;

/// The five libraries a tour is shown with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Library {
    Bootstrap,
    DriverJs,
    Hopscotch,
    IntroJs,
    Shepherd,
}

/// A script or style sheet a library needs in the page.
pub(crate) struct Resource {
    /// A script when true, else a style sheet.
    pub script: bool,
    pub url: &'static str,
    /// A JavaScript expression that is true once the script is in the page.
    pub loaded: Option<&'static str>,
}

pub(super) const BOOTSTRAP_CSS: &str = "https://cdnjs.cloudflare.com/ajax/libs/bootstrap-tour/0.12.0/css/bootstrap-tour-standalone.min.css";
pub(super) const BOOTSTRAP_JS: &str = "https://seleniumbase.github.io/cdn/js/bootstraptour.min.js";
pub(super) const DRIVERJS_CSS: &str =
    "https://cdn.jsdelivr.net/npm/driver.js@0.9.8/dist/driver.min.css";
pub(super) const DRIVERJS_JS: &str =
    "https://cdn.jsdelivr.net/npm/driver.js@0.9.8/dist/driver.min.js";
pub(super) const HOPSCOTCH_CSS: &str =
    "https://cdn.jsdelivr.net/npm/hopscotch@0.3.1/dist/css/hopscotch.min.css";
pub(super) const HOPSCOTCH_JS: &str =
    "https://cdn.jsdelivr.net/npm/hopscotch@0.3.1/dist/js/hopscotch.min.js";
pub(super) const INTROJS_CSS: &str =
    "https://cdn.jsdelivr.net/npm/intro.js@5.1.0/minified/introjs.min.css";
pub(super) const INTROJS_JS: &str = "https://cdn.jsdelivr.net/npm/intro.js@5.1.0/intro.min.js";
pub(super) const SHEPHERD_JS: &str =
    "https://cdnjs.cloudflare.com/ajax/libs/shepherd/1.8.1/js/shepherd.min.js";
pub(super) const SHEPHERD_CSS: [&str; 6] = [
    "https://cdnjs.cloudflare.com/ajax/libs/shepherd/1.8.1/css/shepherd-theme-arrows.css",
    "https://cdnjs.cloudflare.com/ajax/libs/shepherd/1.8.1/css/shepherd-theme-arrows-fix.css",
    "https://cdnjs.cloudflare.com/ajax/libs/shepherd/1.8.1/css/shepherd-theme-default.css",
    "https://cdnjs.cloudflare.com/ajax/libs/shepherd/1.8.1/css/shepherd-theme-dark.css",
    "https://cdnjs.cloudflare.com/ajax/libs/shepherd/1.8.1/css/shepherd-theme-square.css",
    "https://cdnjs.cloudflare.com/ajax/libs/shepherd/1.8.1/css/shepherd-theme-square-dark.css",
];
pub(super) const TETHER_JS: &str =
    "https://cdn.jsdelivr.net/npm/tether@1.4.7/dist/js/tether.min.js";

const BOOTSTRAP_RESOURCES: &[Resource] = &[
    Resource {
        script: false,
        url: BOOTSTRAP_CSS,
        loaded: None,
    },
    Resource {
        script: true,
        url: BOOTSTRAP_JS,
        loaded: Some("typeof window.Tour !== 'undefined'"),
    },
];
const DRIVERJS_RESOURCES: &[Resource] = &[
    Resource {
        script: false,
        url: DRIVERJS_CSS,
        loaded: None,
    },
    Resource {
        script: true,
        url: DRIVERJS_JS,
        loaded: Some("typeof window.Driver !== 'undefined'"),
    },
];
const HOPSCOTCH_RESOURCES: &[Resource] = &[
    Resource {
        script: false,
        url: HOPSCOTCH_CSS,
        loaded: None,
    },
    Resource {
        script: true,
        url: HOPSCOTCH_JS,
        loaded: Some("typeof window.hopscotch !== 'undefined'"),
    },
];
const INTROJS_RESOURCES: &[Resource] = &[
    Resource {
        script: false,
        url: INTROJS_CSS,
        loaded: None,
    },
    Resource {
        script: true,
        url: INTROJS_JS,
        loaded: Some("typeof window.introJs !== 'undefined'"),
    },
];
const SHEPHERD_RESOURCES: &[Resource] = &[
    Resource {
        script: true,
        url: TETHER_JS,
        loaded: Some("typeof window.Tether !== 'undefined'"),
    },
    Resource {
        script: false,
        url: SHEPHERD_CSS[0],
        loaded: None,
    },
    Resource {
        script: false,
        url: SHEPHERD_CSS[1],
        loaded: None,
    },
    Resource {
        script: false,
        url: SHEPHERD_CSS[2],
        loaded: None,
    },
    Resource {
        script: false,
        url: SHEPHERD_CSS[3],
        loaded: None,
    },
    Resource {
        script: false,
        url: SHEPHERD_CSS[4],
        loaded: None,
    },
    Resource {
        script: false,
        url: SHEPHERD_CSS[5],
        loaded: None,
    },
    Resource {
        script: true,
        url: SHEPHERD_JS,
        loaded: Some("typeof window.Shepherd !== 'undefined'"),
    },
];

/// What each library's backdrop looks like (Python's `style_sheet`).
pub(super) const BOOTSTRAP_STYLE: &str = "\
.tour-tour-element {
    pointer-events: none !important;
}
:not(.tour-tour-element) .orphan.tour-tour {
    box-shadow: 0 0 0 88422px rgba(0, 0, 0, 0.42);
    pointer-events: auto !important;
}
";
pub(super) const DRIVERJS_STYLE: &str = "\
.driver-fix-stacking {
    pointer-events: none !important;
}
#driver-popover-item, .popover-class {
    pointer-events: auto !important;
}
button.driver-prev-btn.driver-disabled {
    visibility: hidden;
}
";
pub(super) const HOPSCOTCH_STYLE: &str = "\
.hopscotch-bubble-container {
    font-size: 110%;
}
";
pub(super) const SHEPHERD_STYLE: &str = "\
body.shepherd-active .shepherd-target.shepherd-enabled {
    box-shadow: 0 0 0 99999px rgba(0, 0, 0, 0.20);
    pointer-events: none !important;
    z-index: 9999;
}
body.shepherd-active .shepherd-orphan {
    box-shadow: 0 0 0 99999px rgba(0, 0, 0, 0.20);
    pointer-events: auto;
    z-index: 9999;
}
body.shepherd-active .shepherd-enabled.shepherd-element-attached-top {
    position: relative;
}
body.shepherd-active .shepherd-enabled.shepherd-element-attached-bottom {
    position: relative;
}
body.shepherd-active .shepherd-step {
    pointer-events: auto;
    z-index: 9999;
}
body.shepherd-active {
    pointer-events: none !important;
}
";

pub(super) const SHEPHERD_HEADER: &str = "\
// Shepherd Tour
var tour = new Shepherd.Tour({
    defaults: {
        classes: @CLASSES@,
        scrollTo: true
    }
});
var allButtons = {
    skip: {
        text: \"Skip\",
        action: tour.cancel,
        classes: 'shepherd-button-secondary tour-button-left'
    },
    back: {
        text: \"Back\",
        action: tour.back,
        classes: 'shepherd-button-secondary'
    },
    next: {
        text: \"Next\",
        action: tour.next,
        classes: 'shepherd-button-primary tour-button-right'
    },
};
var firstStepButtons = [allButtons.skip, allButtons.next];
var midTourButtons = [allButtons.back, allButtons.next];
";
pub(super) const BOOTSTRAP_HEADER: &str = "\
// Bootstrap Tour
var tour = new Tour({
    container: 'body',
    animation: true,
    keyboard: true,
    orphan: true,
    smartPlacement: true,
    autoscroll: true,
    backdrop: true,
    backdropContainer: 'body',
    backdropPadding: 3,
});
tour.addSteps([
";
pub(super) const DRIVERJS_HEADER: &str = "\
// DriverJS Tour
var tour = new Driver({
    opacity: 0.24,  // Background opacity (0: no popover / overlay)
    padding: 6,    // Distance of element from around the edges
    allowClose: false, // Whether clicking on overlay should close
    overlayClickNext: false, // Move to next step on overlay click
    doneBtnText: 'Done', // Text that appears on the Done button
    closeBtnText: 'Close', // Text appearing on the Close button
    nextBtnText: 'Next', // Text that appears on the Next button
    prevBtnText: 'Previous', // Text appearing on Previous button
    showButtons: true, // This shows control buttons in the footer
    keyboardControl: true, // (escape to close, arrow keys to move)
    animate: true,   // Animate while changing highlighted element
});
tour.defineSteps([
";
pub(super) const HOPSCOTCH_HEADER: &str = "\
// Hopscotch Tour
var tour = {
id: \"hopscotch_tour\",
steps: [
";
pub(super) const INTROJS_HEADER: &str = "\
// IntroJS Tour
function startIntro(){
var intro = introJs();
intro.setOptions({
steps: [
";

pub(super) const BOOTSTRAP_FOOTER_PLAY: &str = "\
]);
// Initialize the tour
tour.init();
// Start the tour
tour.start();
// Fix timing issue by restarting tour immediately
tour.restart();
// Save for later
$tour = tour;
";
pub(super) const BOOTSTRAP_FOOTER_EXPORT: &str = "\
]);
// Initialize the tour
tour.init();
// Start the tour
tour.start();
$tour = tour;
$tour.restart();
";
pub(super) const DRIVERJS_FOOTER: &str = "\
]
);
// Start the tour!
tour.start();
$tour = tour;
";
pub(super) const HOPSCOTCH_FOOTER: &str = "\
]
};
// Start the tour!
hopscotch.startTour(tour);
$tour = hopscotch;
";
pub(super) const INTROJS_FOOTER: &str = "\
]
});
intro.setOption(\"disableInteraction\", true);
intro.setOption(\"overlayOpacity\", .29);
intro.setOption(\"scrollToElement\", true);
intro.setOption(\"keyboardNavigation\", true);
intro.setOption(\"exitOnEsc\", true);
intro.setOption(\"hidePrev\", true);
intro.setOption(\"nextToDone\", true);
intro.setOption(\"exitOnOverlayClick\", false);
intro.setOption(\"showStepNumbers\", false);
intro.setOption(\"showProgress\", false);
intro.start();
$tour = intro;
};
// Start the tour
startIntro();
";
pub(super) const SHEPHERD_FOOTER: &str = "\
// Start the tour
tour.start();
$tour = tour;
";

/// Page-side keys for a library, which are added once to a page.
pub(super) const SHEPHERD_KEYS: &str = "\
if (!window.__sbTourKeysShepherd) {
    window.__sbTourKeysShepherd = true;
    document.body.addEventListener('keyup', function (event) {
        if (event.key === 'PageUp' || event.key === 'ArrowLeft') {
            Shepherd.activeTour.back(); }
        if (event.key === 'PageDown' || event.key === 'ArrowRight') {
            Shepherd.activeTour.next(); }
    });
}
";
const DRIVERJS_KEYS: &str = "\
if (!window.__sbTourKeysDriver) {
    window.__sbTourKeysDriver = true;
    document.body.addEventListener('keyup', function (event) {
        if (event.key === 'PageUp') { $tour.movePrevious(); }
        if (event.key === 'PageDown') { $tour.moveNext(); }
    });
}
";
const HOPSCOTCH_KEYS: &str = "\
if (!window.__sbTourKeysHopscotch) {
    window.__sbTourKeysHopscotch = true;
    document.body.addEventListener('keyup', function (event) {
        if (event.key === 'PageUp' || event.key === 'ArrowLeft') {
            $tour.prevStep(); }
        if (event.key === 'PageDown' || event.key === 'ArrowRight') {
            $tour.nextStep(); }
    });
}
";
const INTROJS_KEYS: &str = "\
if (!window.__sbTourKeysIntro) {
    window.__sbTourKeysIntro = true;
    document.body.addEventListener('keyup', function (event) {
        if (event.key === 'PageUp') { $tour.previousStep(); }
        if (event.key === 'PageDown') { $tour.nextStep(); }
    });
}
";

/// The three functions a script exported from a tour starts with.
pub(super) const EXPORT_INJECTORS: &str = "\
function injectCSS(css_link) {var head = document.getElementsByTagName(\"head\")[0];\
var link = document.createElement(\"link\");link.rel = \"stylesheet\";\
link.type = \"text/css\";link.href = css_link;link.crossorigin = \"anonymous\";\
head.appendChild(link);};
function injectJS(js_link) {var head = document.getElementsByTagName(\"head\")[0];\
var script = document.createElement(\"script\");script.src = js_link;script.defer;\
script.type=\"text/javascript\";script.crossorigin = \"anonymous\";\
script.onload = function() { null };head.appendChild(script);};
function injectStyle(css) {var head = document.getElementsByTagName(\"head\")[0];\
var style = document.createElement(\"style\");style.type = \"text/css\";\
style.appendChild(document.createTextNode(css));head.appendChild(style);};
";

impl Library {
    /// The scripts and style sheets the library needs, in loading order.
    pub(crate) fn resources(self) -> &'static [Resource] {
        match self {
            Self::Bootstrap => BOOTSTRAP_RESOURCES,
            Self::DriverJs => DRIVERJS_RESOURCES,
            Self::Hopscotch => HOPSCOTCH_RESOURCES,
            Self::IntroJs => INTROJS_RESOURCES,
            Self::Shepherd => SHEPHERD_RESOURCES,
        }
    }

    /// Whether jQuery has to be in the page first.
    pub(crate) fn needs_jquery(self) -> bool {
        self == Self::Bootstrap
    }

    /// An element that shows once the tour has started, if there is a
    /// reliable one.
    pub(crate) fn ready_selector(self) -> Option<&'static str> {
        match self {
            Self::Shepherd => Some("a.tour-button-right"),
            Self::Bootstrap => Some(".tour-tour"),
            Self::Hopscotch => Some("button.hopscotch-next"),
            Self::DriverJs | Self::IntroJs => None,
        }
    }

    /// Whether the page's focus is taken off the element that had it before
    /// the tour started (Python does not for `DriverJS`, which focuses its Next
    /// button).
    pub(crate) fn blurs_focus(self) -> bool {
        self != Self::DriverJs
    }

    /// Whether the library plays on by itself after a time, so that the
    /// player has no timer of its own to keep (Bootstrap Tour: `duration`).
    pub(crate) fn times_its_own_steps(self) -> bool {
        self == Self::Bootstrap
    }

    /// The JavaScript global that tells the library has loaded.
    pub(super) fn global(self) -> &'static str {
        match self {
            Self::Bootstrap => "Tour",
            Self::DriverJs => "Driver",
            Self::Hopscotch => "hopscotch",
            Self::IntroJs => "introJs",
            Self::Shepherd => "Shepherd",
        }
    }

    /// A script that tells whether the tour is still showing a step.
    ///
    /// It returns `{active, key, pending?, element?}`: `active` when a step is
    /// showing, `key` for what the step is (it changes with the step), and,
    /// for Shepherd, `pending` when the tour runs but its step is not open.
    /// It throws when there is no tour any more, which is how the end of a tour
    /// (and a closed window) shows.
    pub(crate) fn probe_script(self) -> &'static str {
        match self {
            Self::Shepherd => {
                "var s = Shepherd.activeTour.currentStep; var a = s.options.attachTo; \
                 var el = a ? String(a.element) : ''; var open = !!s.isOpen(); \
                 return {active: open, pending: !open, key: el + '|' + String(s.options.text), \
                 element: el};"
            }
            Self::Bootstrap => "return {active: $tour.ended() === false, key: ''};",
            Self::DriverJs => {
                "var on = !!$tour.isActivated; var b = document.querySelector('.driver-next-btn'); \
                 if (on && b) { b.focus(); } return {active: on, key: String($tour.currentStep)};"
            }
            Self::Hopscotch => {
                "return {active: !!$tour.isActive, key: String($tour.getCurrStepNum())};"
            }
            Self::IntroJs => {
                "var s = $tour._currentStep; \
                 return {active: s !== null && s !== undefined, key: String(s)};"
            }
        }
    }

    /// A script that goes on to the next step.
    pub(crate) fn advance_script(self) -> &'static str {
        match self {
            Self::Shepherd => "Shepherd.activeTour.next();",
            Self::Bootstrap => "$tour.next();",
            Self::DriverJs => "$tour.moveNext();",
            Self::Hopscotch => "$tour.nextStep();",
            Self::IntroJs => "try { $tour.nextStep(); } catch (e) { $tour.exit(); }",
        }
    }

    /// The arrow and page keys, which Python adds for the libraries that do
    /// not handle them (once to a page).
    pub(super) fn keys_script(self) -> Option<&'static str> {
        match self {
            Self::Shepherd => Some(SHEPHERD_KEYS),
            Self::DriverJs => Some(DRIVERJS_KEYS),
            Self::Hopscotch => Some(HOPSCOTCH_KEYS),
            Self::IntroJs => Some(INTROJS_KEYS),
            Self::Bootstrap => None,
        }
    }

    /// Where a step sits when it has no alignment.
    pub(super) fn default_alignment(self) -> TourAlignment {
        match self {
            Self::Hopscotch | Self::DriverJs => TourAlignment::Bottom,
            Self::Bootstrap | Self::IntroJs | Self::Shepherd => TourAlignment::Top,
        }
    }
}

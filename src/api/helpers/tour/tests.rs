use super::assets::SHEPHERD_KEYS;
use super::render::js_single;
use super::*;

fn tour(theme: impl Into<TourTheme>) -> Tour {
    let mut tour = Tour::new(theme);
    tour.add_step(TourStep::new("Welcome"));
    tour.add_step(TourStep {
        message: "Click it".into(),
        selector: Some("#go".into()),
        ..TourStep::default()
    });
    tour
}

fn plan(tour: &Tour) -> TourPlan {
    tour.plan("default", None, &IntroJsColors::default())
        .expect("a plan")
}

#[test]
fn python_theme_names_are_read_in_any_case() {
    let read = |text: &str| text.parse::<TourTheme>().expect("parse value");
    assert_eq!(read("Bootstrap"), TourTheme::Bootstrap);
    assert_eq!(read("hopscotch"), TourTheme::Hopscotch);
    assert_eq!(read("INTRO"), TourTheme::IntroJs);
    assert_eq!(read("introjs"), TourTheme::IntroJs);
    assert_eq!(read("driver"), TourTheme::DriverJs);
    assert_eq!(read("DriverJS"), TourTheme::DriverJs);
    assert_eq!(read("shepherd"), TourTheme::Shepherd(ShepherdTheme::Light));
    assert_eq!(read("arrows"), TourTheme::Shepherd(ShepherdTheme::Light));
    assert_eq!(read("dark"), TourTheme::Shepherd(ShepherdTheme::Dark));
    assert_eq!(read("default"), TourTheme::Shepherd(ShepherdTheme::Default));
    assert_eq!(read("square"), TourTheme::Shepherd(ShepherdTheme::Square));
    assert_eq!(
        read("square-dark"),
        TourTheme::Shepherd(ShepherdTheme::SquareDark)
    );
    assert!("neon".parse::<TourTheme>().is_err());
    assert!("middle".parse::<TourAlignment>().is_err());
    assert_eq!(
        "Left".parse::<TourAlignment>().expect("parse value"),
        TourAlignment::Left
    );
    assert_eq!(TourTheme::default(), TourTheme::IntroJs);
}

#[test]
fn a_name_or_none_is_the_default_name() {
    assert_eq!(name_or_default(None), "default");
    assert_eq!(name_or_default(Some("")), "default");
    assert_eq!(name_or_default(Some("intro")), "intro");
}

#[test]
fn selectors_are_made_css() {
    assert_eq!(
        normalize_selector("name=q").expect("normalize selector should succeed"),
        "[name=\"q\"]"
    );
    assert_eq!(
        normalize_selector("&q").expect("normalize selector should succeed"),
        "[name=\"q\"]"
    );
    assert_eq!(
        normalize_selector("//div[@id='x']").expect("normalize selector should succeed"),
        "div[id='x']"
    );
    assert_eq!(
        normalize_selector("#go > a").expect("normalize selector should succeed"),
        "#go > a"
    );
    assert!(normalize_selector("//div[text()='x']").is_err());
}

#[test]
fn a_shepherd_tour_has_the_python_buttons_classes_and_start() {
    let mut tour = Tour::new(ShepherdTheme::Dark);
    tour.add_step(TourStep::new("It's <b>here</b>"));
    tour.add_step(TourStep {
        message: "Click".into(),
        selector: Some("#go".into()),
        title: Some("Go".into()),
        theme: Some(ShepherdTheme::Square),
        alignment: Some(TourAlignment::Right),
        ..TourStep::default()
    });
    let script = plan(&tour).script;
    assert!(script.contains("classes: 'shepherd-theme-dark',\n        scrollTo: true"));
    assert!(script.contains("var firstStepButtons = [allButtons.skip, allButtons.next];"));
    // The first step: no element, so the orphan class; the first buttons;
    // the message with its quote escaped.
    assert!(script.contains("tour.addStep('default', {\n    title: '',\n    classes: 'shepherd-theme-dark shepherd-orphan',\n    text: 'It\\'s <b>here</b>',\n    attachTo: {element: 'html', on: 'top'},\n    buttons: firstStepButtons,"));
    // The second: its own theme, title and alignment; the other buttons.
    assert!(script.contains("title: 'Go',\n    classes: 'shepherd-theme-square',\n    text: 'Click',\n    attachTo: {element: '#go', on: 'right'},\n    buttons: midTourButtons,"));
    assert!(script.ends_with(&format!("tour.start();\n$tour = tour;\n{SHEPHERD_KEYS}")));
}

#[test]
fn a_bootstrap_tour_takes_its_durations_from_the_step_or_the_interval() {
    let mut tour = Tour::new(TourTheme::Bootstrap);
    tour.add_step(TourStep::new("One"));
    tour.add_step(TourStep {
        message: "Two".into(),
        selector: Some("#go p".into()),
        duration: Some(Duration::from_secs(3)),
        alignment: Some(TourAlignment::Left),
        ..TourStep::default()
    });
    let manual = plan(&tour).script;
    assert!(manual.starts_with("// Bootstrap Tour\nvar tour = new Tour({"));
    assert!(manual.contains("backdrop: false,"));
    assert!(manual.contains("element: '#go p:first',"));
    assert!(manual.contains("placement: 'left',"));
    assert!(manual.contains("duration: 0,"));
    assert!(manual.contains("duration: 3000,"));
    assert!(manual.ends_with("tour.restart();\n// Save for later\n$tour = tour;\n"));

    // An interval fills the steps without a duration, with 1 s as the
    // least; a bootstrap tour keeps its own time, so the player has none.
    let colors = IntroJsColors::default();
    let timed = tour
        .plan("default", Some(Duration::from_millis(200)), &colors)
        .expect("build window plan");
    assert!(timed.script.contains("duration: 1000,"));
    assert!(timed.script.contains("duration: 3000,"));
    assert_eq!(timed.autoplay, None);
}

#[test]
fn a_driverjs_step_without_a_title_shows_its_message_as_the_title() {
    let script = plan(&tour(TourTheme::DriverJs)).script;
    assert!(script.contains("// DriverJS Tour\nvar tour = new Driver({"));
    assert!(script.contains("tour.defineSteps([\n"));
    let message = "<font size=\"3\" color=\"#33477B\"><b>Welcome</b></font>";
    assert!(script.contains(&format!(
        "element: 'body',\n    animate: false,\n    popover: {{\n      className: 'popover-class',\n      title: '{message}',\n      description: '',\n      position: 'mid-center',"
    )));
    assert!(script.contains("element: '#go',\n    animate: true,"));
    assert!(script.contains("position: 'bottom',"));

    let mut titled = Tour::new(TourTheme::DriverJs);
    titled.add_step(TourStep {
        message: "Body".into(),
        selector: Some("#go".into()),
        title: Some("Head".into()),
        ..TourStep::default()
    });
    let script = plan(&titled).script;
    assert!(script.contains("title: 'Head',"));
    assert!(
        script.contains("description: '<font size=\"3\" color=\"#33477B\"><b>Body</b></font>',")
    );
}

#[test]
fn hopscotch_points_a_step_without_an_element_at_the_head() {
    let script = plan(&tour(TourTheme::Hopscotch)).script;
    assert!(script.starts_with("// Hopscotch Tour\nvar tour = {\nid: \"hopscotch_tour\","));
    assert!(script.contains(
        "target: 'head',\n    title: '',\n    content: 'Welcome',\n    arrowOffset: '200',\n    showPrevButton: 'true',\n    scrollDuration: '550',\n    placement: 'bottom'},"
    ));
    assert!(script.contains("target: '#go',"));
    assert!(script.contains("$tour = hopscotch;"));
}

#[test]
fn an_introjs_step_puts_its_title_above_the_message() {
    let mut tour = Tour::new(TourTheme::IntroJs);
    tour.add_step(TourStep {
        message: "Body".into(),
        selector: Some("#go".into()),
        title: Some("Head".into()),
        alignment: Some(TourAlignment::Bottom),
        ..TourStep::default()
    });
    tour.add_step(TourStep::new("Plain"));
    let script = plan(&tour).script;
    assert!(script.starts_with("// IntroJS Tour\nfunction startIntro(){\nvar intro = introJs();"));
    assert!(script.contains(
        "{element: '#go',\nintro: '<font size=\"3\" color=\"#33477B\"><center><b>Head</b></center><hr>Body</font>',\nposition: 'bottom'},"
    ));
    assert!(
        script.contains(
            "{intro: '<font size=\"3\" color=\"#33477B\">Plain</font>',\nposition: 'top'},"
        )
    );
    assert!(script.contains("intro.setOption(\"nextToDone\", true);"));
    assert!(script.contains("$tour = intro;\n};\n// Start the tour\nstartIntro();\n"));
}

#[test]
fn the_first_step_is_waited_for_only_when_it_has_an_element() {
    assert_eq!(plan(&tour(TourTheme::IntroJs)).first_selector, None);
    let mut tour = Tour::new(TourTheme::IntroJs);
    tour.add_step(TourStep {
        message: "x".into(),
        selector: Some("#first".into()),
        ..TourStep::default()
    });
    assert_eq!(plan(&tour).first_selector.as_deref(), Some("#first"));
}

#[test]
fn a_tour_without_steps_cannot_be_played() {
    let error = Tour::new(TourTheme::IntroJs)
        .plan("empty", None, &IntroJsColors::default())
        .err()
        .expect("an error");
    assert!(
        error.to_string().contains("Tour {empty} has no steps!"),
        "{error}"
    );
}

#[test]
fn an_interval_is_at_least_half_a_second_and_zero_is_none() {
    let colors = IntroJsColors::default();
    let tour = tour(TourTheme::IntroJs);
    let at = |interval| {
        tour.plan("default", interval, &colors)
            .expect("build window plan")
            .autoplay
    };
    assert_eq!(at(None), None);
    assert_eq!(at(Some(Duration::ZERO)), None);
    assert_eq!(at(Some(Duration::from_millis(100))), Some(MIN_INTERVAL));
    assert_eq!(
        at(Some(Duration::from_secs(2))),
        Some(Duration::from_secs(2))
    );
}

#[test]
fn every_library_has_a_probe_and_an_advance_script_and_its_resources() {
    for theme in [
        TourTheme::Bootstrap,
        TourTheme::DriverJs,
        TourTheme::Hopscotch,
        TourTheme::IntroJs,
        TourTheme::Shepherd(ShepherdTheme::Light),
    ] {
        let library = tour(theme).library();
        assert!(library.probe_script().contains("return"), "{theme:?}");
        assert!(!library.advance_script().is_empty(), "{theme:?}");
        let resources = library.resources();
        assert!(
            resources.iter().any(|resource| resource.script),
            "{theme:?}"
        );
        assert!(
            resources
                .iter()
                .all(|resource| resource.url.starts_with("https://"))
        );
    }
}

#[test]
fn introjs_colours_must_be_hex_and_none_resets_them() {
    let colors = IntroJsColors::try_new(Some("#f26721"), Some("#abc")).expect("construct instance");
    assert_eq!(
        (colors.theme_color(), colors.hover_color()),
        ("#f26721", "#abc")
    );
    let style = colors.style();
    assert!(
        style.contains(
            "background-color: #f26721 !important;\n    border: 1px solid #abc !important;"
        )
    );
    assert!(style.contains(".introjs-button.introjs-skipbutton {\n    color: #f26721;"));
    assert_eq!(
        IntroJsColors::try_new(None, None).expect("construct instance"),
        IntroJsColors::default()
    );
    for bad in ["red", "#12", "#12345", "#1234567", "f26721", "#ggg", "#12 "] {
        let error = IntroJsColors::try_new(Some(bad), None)
            .expect_err("IntroJsColors::try_new should fail");
        assert_eq!(
            error.to_string(),
            "invalid configuration: Expecting a hex value color that starts with \"#\"!",
            "{bad}"
        );
        assert!(IntroJsColors::try_new(None, Some(bad)).is_err(), "{bad}");
    }
}

#[test]
fn an_exported_tour_loads_its_page_its_library_and_plays() {
    let mut tour = Tour::new(ShepherdTheme::default());
    tour.add_step(TourStep::new("Hi"));
    let script = tour.export_script(
        "default",
        "https://a.test/x?y=\"1\"",
        &IntroJsColors::default(),
    );
    assert!(script.starts_with("////////  Load Tour Start Page (if not there now)  ////////"));
    assert!(script.contains("if (window.location.href != \"https://a.test/x?y=\\\"1\\\"\") {"));
    assert!(script.contains("function injectCSS(css_link)"));
    assert!(script.contains(
        "injectJS(\"https://cdn.jsdelivr.net/npm/tether@1.4.7/dist/js/tether.min.js\");"
    ));
    assert!(script.contains(
        "injectJS(\"https://cdnjs.cloudflare.com/ajax/libs/shepherd/1.8.1/js/shepherd.min.js\");"
    ));
    assert!(script.contains("function loadTour() { if ( typeof Shepherd !== \"undefined\" ) {"));
    assert!(script.contains("tour.addStep('default', {"));
    assert!(script.ends_with("} else { window.setTimeout(\"loadTour();\",100); } }\nloadTour()\n"));
    // It has no keys of its own and no waiting for the first element.
    assert!(!script.contains("__sbTourKeys"));

    let mut intro = Tour::new(TourTheme::IntroJs);
    intro.add_step(TourStep::new("Hi"));
    let colors = IntroJsColors::try_new(Some("#111111"), None).expect("construct instance");
    let script = intro.export_script("default", "data:,", &colors);
    assert!(
        script.contains("injectJS(\"https://cdn.jsdelivr.net/npm/intro.js@5.1.0/intro.min.js\");")
    );
    assert!(script.contains("background-color: #111111 !important;"));
    assert!(script.contains("typeof introJs !== \"undefined\""));
}

#[tokio::test(start_paused = true)]
async fn a_step_is_due_when_it_has_been_shown_for_the_interval() {
    let mut clock = Autoplay::new(Duration::from_millis(500));
    // The first sight of a step starts its interval.
    assert!(!clock.observe("one"));
    tokio::time::advance(Duration::from_millis(499)).await;
    assert!(!clock.observe("one"));
    tokio::time::advance(Duration::from_millis(1)).await;
    assert!(clock.observe("one"));
    // The tour goes on: the next step gets a whole interval.
    clock.restart("two");
    assert!(!clock.observe("two"));
    tokio::time::advance(Duration::from_millis(500)).await;
    assert!(clock.observe("two"));
}

#[tokio::test(start_paused = true)]
async fn a_step_the_person_moved_to_gets_a_new_interval() {
    let mut clock = Autoplay::new(Duration::from_secs(2));
    assert!(!clock.observe("one"));
    tokio::time::advance(Duration::from_millis(1900)).await;
    // The person pressed Next before the interval was up.
    assert!(!clock.observe("two"));
    tokio::time::advance(Duration::from_millis(1900)).await;
    assert!(!clock.observe("two"));
    tokio::time::advance(Duration::from_millis(100)).await;
    assert!(clock.observe("two"));
}

#[test]
fn step_titles_escape_html_across_all_libraries() {
    let hostile_title = "</center><img src=x onerror=alert(1)> & ' \"";
    for theme in [
        TourTheme::IntroJs,
        TourTheme::DriverJs,
        TourTheme::Bootstrap,
        TourTheme::Hopscotch,
        TourTheme::Shepherd(ShepherdTheme::Light),
    ] {
        let mut tour = Tour::new(theme);
        tour.add_step(TourStep {
            message: "Body <b>html</b>".into(),
            selector: Some("#go".into()),
            title: Some(hostile_title.into()),
            ..TourStep::default()
        });
        let script = plan(&tour).script;
        assert!(
            !script.contains("<img src=x"),
            "unescaped HTML tag in {theme:?}: {script}"
        );
        assert!(
            !script.contains("</center><img"),
            "unescaped closing tag in {theme:?}: {script}"
        );
        assert!(
            script.contains("&lt;/center&gt;&lt;img src=x onerror=alert(1)&gt; &amp; &#39; &quot;"),
            "missing escaped title in {theme:?}: {script}"
        );
    }
}

#[test]
fn js_strings_escape_quotes_controls_line_separators_and_script_breakouts() {
    let hostile_js =
        "a'b\"c\\d\ne\rf\tg\x001\u{2028}\u{2029}</script><script>alert(1)</SCRIPT><!--";
    let single = js_single(hostile_js);
    assert!(single.starts_with('\'') && single.ends_with('\''));
    assert!(!single[1..single.len() - 1].contains('\n'));
    assert!(!single[1..single.len() - 1].contains('\r'));
    assert!(!single[1..single.len() - 1].contains('\t'));
    assert!(!single[1..single.len() - 1].contains('\0'));
    assert!(!single.contains('\u{2028}') && !single.contains('\u{2029}'));
    assert!(!single.to_ascii_lowercase().contains("</script"));
    assert!(!single.contains("<!--"));
    assert!(single.contains("\\u00001"));
    assert!(single.contains("\\u003c/script>"));
    assert!(single.contains("\\u003c/SCRIPT>"));
    assert!(single.contains("\\u003c!--"));
    // Step HTML formatting like `<b>` remains intact inside `js_single`.
    assert_eq!(js_single("It's <b>here</b>"), "'It\\'s <b>here</b>'");

    let mut tour = Tour::new(TourTheme::Shepherd(ShepherdTheme::Light));
    tour.add_step(TourStep {
        message: hostile_js.into(),
        selector: Some("div[title='x']</script>".into()),
        title: Some("Title".into()),
        ..TourStep::default()
    });
    let exported = tour.export_script(
        "name';alert(1);//</script>",
        "https://a.test/?x=</script><!--",
        &IntroJsColors::default(),
    );
    assert!(!exported.to_ascii_lowercase().contains("</script"));
    assert!(!exported.contains("<!--"));
    assert!(exported.contains("\\u003c/script"));
}

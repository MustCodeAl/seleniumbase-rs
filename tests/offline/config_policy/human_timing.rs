//! Unit tests for human typing timing, Bézier mouse movements, and BaseCase human actions.

use seleniumbase_rs::sb_cdp::human::humanize::{Point, bezier_mouse_path, keystroke_delays};

#[test]
fn keystroke_delays_within_human_pace_range() {
    let text = "Hello, world! This is a human typing test.";
    let min_ms = 50;
    let max_ms = 120;
    let seed = 42;
    let delays = keystroke_delays(text, min_ms, max_ms, seed);

    assert_eq!(delays.len(), text.chars().count());

    for (ch, delay) in text.chars().zip(&delays) {
        assert!(
            *delay >= min_ms,
            "delay {delay} for char '{ch}' was below min {min_ms}"
        );
        // Space or punctuation can add natural pause, but base is clamped
        let allowed_max = if ch.is_whitespace() {
            max_ms + (max_ms - min_ms)
        } else {
            max_ms
        };
        assert!(
            *delay <= allowed_max,
            "delay {delay} for char '{ch}' exceeded allowed max {allowed_max}"
        );
    }

    // Verify there is natural jitter (values are not all identical)
    let first = delays[0];
    let has_variation = delays.iter().any(|d| *d != first);
    assert!(has_variation, "keystroke delays should have natural jitter");
}

#[test]
fn bezier_mouse_path_geometry_and_curve() {
    let start = Point::new(100.0, 100.0);
    let end = Point::new(600.0, 450.0);
    let steps = 24;
    let seed = 12345;

    let path = bezier_mouse_path(start, end, steps, seed);
    assert_eq!(path.len(), steps as usize);
    assert_eq!(path[0], start);
    assert_eq!(path[steps as usize - 1], end);

    // Verify points do not lie strictly on a straight line (they follow a curve)
    let mut max_deviation = 0.0_f64;
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let line_len = (dx * dx + dy * dy).sqrt();

    for pt in &path[1..steps as usize - 1] {
        // Distance from point to line (start -> end)
        let numerator = (dy * pt.x - dx * pt.y + end.x * start.y - end.y * start.x).abs();
        let dist = numerator / line_len;
        if dist > max_deviation {
            max_deviation = dist;
        }
    }

    assert!(
        max_deviation > 2.0,
        "bezier path must exhibit realistic curve deviation from linear segment, got {max_deviation}"
    );
}

#[test]
fn human_typing_deterministic_with_same_seed() {
    let text = "Consistency test";
    let a = keystroke_delays(text, 50, 120, 999);
    let b = keystroke_delays(text, 50, 120, 999);
    assert_eq!(a, b);

    let c = keystroke_delays(text, 50, 120, 1000);
    assert_ne!(a, c);
}

#[cfg(feature = "test-util")]
mod page_human {
    use seleniumbase_rs::sb_cdp::{Browser, MockCtrl, Page, Point};
    use serde_json::{Value, json};

    fn value(v: Value) -> Value {
        json!({ "result": { "value": v } })
    }

    async fn page_with_element() -> (Page, MockCtrl) {
        let (browser, mock) = Browser::new_mocked();
        mock.on("Runtime.evaluate", |params| {
            let expression = params["expression"].as_str().unwrap_or_default();
            Ok(if expression.contains("window.innerWidth") {
                value(json!([1000.0, 800.0]))
            } else if expression.contains("__sbcdp.center(") {
                value(json!({ "x": 500.0, "y": 400.0, "covered": false }))
            } else if expression.contains("__sbcdp.rectOf(") {
                value(json!({ "x": 400.0, "y": 375.0, "width": 200.0, "height": 50.0 }))
            } else if expression.contains("__sbcdp.info(") {
                value(json!({
                    "tag": "button", "text": "", "html": "", "attributes": {}, "visible": true,
                    "rect": { "x": 400.0, "y": 375.0, "width": 200.0, "height": 50.0 },
                }))
            } else if expression.contains(".length > 0") || expression.contains(".some(") {
                value(json!(true))
            } else {
                value(Value::Null)
            })
        });
        (
            browser
                .default_page()
                .await
                .expect("default page should succeed"),
            mock,
        )
    }

    fn mouse_events(mock: &MockCtrl, kind: &str) -> Vec<Point> {
        mock.calls_to("Input.dispatchMouseEvent")
            .into_iter()
            .filter(|call| call.params["type"] == kind)
            .map(|call| {
                Point::new(
                    call.params["x"].as_f64().expect("JSON value should be f64"),
                    call.params["y"].as_f64().expect("JSON value should be f64"),
                )
            })
            .collect()
    }

    fn typed_result(mock: &MockCtrl) -> String {
        let mut field = String::new();
        for call in mock.calls_to("Input.dispatchKeyEvent") {
            if !matches!(call.params["type"].as_str(), Some("keyDown" | "rawKeyDown")) {
                continue;
            }
            match call.params["key"]
                .as_str()
                .expect("JSON value should be a string")
            {
                "Shift" | "Control" | "Alt" | "Meta" => {}
                "Backspace" => {
                    field.pop();
                }
                "Enter" => field.push('\n'),
                "Tab" => field.push('\t'),
                key => field.push_str(key),
            }
        }
        field
    }

    #[tokio::test(start_paused = true)]
    async fn page_human_click_uses_the_human_engine_path_and_click() {
        let (page, mock) = page_with_element().await;

        page.human_click("#submit")
            .await
            .expect("human click should succeed");

        let moves = mouse_events(&mock, "mouseMoved");
        assert!(
            moves.len() > 10,
            "Page::human_click moves along a multi-step curved path, got {}",
            moves.len()
        );
        assert_eq!(mouse_events(&mock, "mousePressed").len(), 1);
        assert_eq!(mouse_events(&mock, "mouseReleased").len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn page_human_type_focuses_with_human_path_and_types_text() {
        let (page, mock) = page_with_element().await;

        page.human_type("#input", "hi")
            .await
            .expect("human type should succeed");

        assert!(mouse_events(&mock, "mouseMoved").len() > 10);
        assert_eq!(mouse_events(&mock, "mousePressed").len(), 1);
        assert_eq!(typed_result(&mock), "hi");
    }
}

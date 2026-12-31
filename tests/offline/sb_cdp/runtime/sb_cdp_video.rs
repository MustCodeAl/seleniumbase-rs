//! CI run video capture tests against a scripted browser, without requiring ffmpeg.
//! Run with `cargo test --features test-util --test offline sb_cdp_video`.

#![cfg(feature = "test-util")]

use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use seleniumbase_rs::ErrorKind;
use seleniumbase_rs::sb_cdp::{
    Browser, MockCtrl, Page, ScreencastFormat, VideoFormat, VideoOptions,
};
use serde_json::json;

async fn page() -> (Page, MockCtrl) {
    let (browser, mock) = Browser::new_mocked();
    (
        browser
            .default_page()
            .await
            .expect("default page should succeed"),
        mock,
    )
}

#[test_log::test(tokio::test)]
async fn screencast_collects_frames_acks_each_and_writes_to_disk() {
    let (page, mock) = page().await;

    let recorder = page
        .start_video_with(
            VideoOptions::new()
                .format(ScreencastFormat::Png)
                .quality(90)
                .max_width(1280)
                .max_height(720)
                .every_nth_frame(2)
                .fps(24),
        )
        .await
        .expect("start video with should succeed");

    let start = &mock.calls_to("Page.startScreencast")[0].params;
    assert_eq!(start["format"], "png");
    assert_eq!(start["quality"], 90);
    assert_eq!(start["maxWidth"], 1280);
    assert_eq!(start["maxHeight"], 720);
    assert_eq!(start["everyNthFrame"], 2);

    let frame1 = base64::engine::general_purpose::STANDARD.encode(b"PNGDATA1");
    let frame2 = base64::engine::general_purpose::STANDARD.encode(b"PNGDATA2");
    mock.emit(
        "Page.screencastFrame",
        json!({
            "data": frame1,
            "metadata": { "timestamp": 100.5 },
            "sessionId": 11
        }),
        Some("S1"),
    );
    mock.emit(
        "Page.screencastFrame",
        json!({
            "data": frame2,
            "metadata": { "timestamp": 100.6 },
            "sessionId": 12
        }),
        Some("S1"),
    );

    tokio::time::timeout(Duration::from_secs(2), async {
        while recorder.frame_count() < 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("two screencast frames received");
    assert_eq!(recorder.frame_count(), 2);

    let capture = recorder.stop().await.expect("stop session or service");
    assert_eq!(mock.calls_to("Page.stopScreencast").len(), 1);

    let acks = mock.calls_to("Page.screencastFrameAck");
    assert_eq!(acks.len(), 2);
    assert_eq!(acks[0].params["sessionId"], 11);
    assert_eq!(acks[1].params["sessionId"], 12);

    assert_eq!(capture.frame_count(), 2);
    assert!(!capture.is_empty());
    assert_eq!(capture.frames()[0].data, b"PNGDATA1");
    assert_eq!(capture.frames()[1].timestamp, Some(100.6));

    let dir = tempfile::tempdir().expect("create temp directory");
    let written = capture
        .write_frames(dir.path())
        .expect("write frames should succeed");
    assert_eq!(written.len(), 2);
    assert!(written[0].ends_with("frame_000001.png"));
    assert_eq!(
        std::fs::read(&written[1]).expect("read file bytes"),
        b"PNGDATA2"
    );

    // Missing ffmpeg binary returns a clear ErrorKind::Unsupported.
    let err = capture
        .encode_with_binary(
            Path::new("/nonexistent/path/to/ffmpeg"),
            &dir.path().join("out.mp4"),
            VideoFormat::Mp4,
        )
        .expect_err("encode with binary should fail");
    assert!(matches!(err.kind(), ErrorKind::Unsupported(_)));
}

#[test_log::test(tokio::test)]
async fn encoding_empty_capture_returns_invalid_config() {
    let (page, _mock) = page().await;
    let recorder = page
        .start_video()
        .await
        .expect("start video should succeed");
    let capture = recorder.stop().await.expect("stop session or service");
    assert!(capture.is_empty());

    let dir = tempfile::tempdir().expect("create temp directory");
    let err = capture
        .encode_with_binary(
            Path::new("/nonexistent/ffmpeg"),
            &dir.path().join("empty.webm"),
            VideoFormat::Webm,
        )
        .expect_err("encode with binary should fail");
    assert!(matches!(err.kind(), ErrorKind::InvalidConfig(_)));
}

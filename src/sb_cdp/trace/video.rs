//! CI run video capture via CDP `Page.startScreencast` and optional `ffmpeg` encoding.
//!
//! [`Page::start_video`] begins collecting screencast frames and acknowledging
//! each frame with `Page.screencastFrameAck`. Calling [`VideoRecorder::stop`]
//! returns a [`VideoCapture`] whose frames can be written to disk directly
//! ([`VideoCapture::write_frames`]) or encoded into MP4/WebM via `ffmpeg`
//! ([`VideoCapture::encode`]).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::client::CdpEvent;
use super::core::TabCore;
use super::page::Page;
use super::sync::locked;
use crate::error::{ErrorKind, SeleniumBaseError};

const DEFAULT_MAX_FRAMES: usize = 10_000;
const DEFAULT_FPS: u32 = 15;
const DEFAULT_QUALITY: u8 = 80;

/// Image encoding used for individual CDP screencast frames.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScreencastFormat {
    /// JPEG frames (default, smaller).
    #[default]
    Jpeg,
    /// Lossless PNG frames.
    Png,
}

impl ScreencastFormat {
    fn as_cdp_str(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }
}

/// Output container format for [`VideoCapture::encode`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VideoFormat {
    /// H.264 MP4 (`libx264`, `yuv420p`).
    #[default]
    Mp4,
    /// VP9 `WebM` (`libvpx-vp9`).
    Webm,
}

impl VideoFormat {
    /// File extension for this video format (`"mp4"` or `"webm"`).
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Webm => "webm",
        }
    }
}

/// Configuration for [`Page::start_video_with`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct VideoOptions {
    /// Frame image format (`jpeg` or `png`).
    pub format: ScreencastFormat,
    /// JPEG compression quality (`0..=100`).
    pub quality: u8,
    /// Optional maximum frame width in pixels.
    pub max_width: Option<u32>,
    /// Optional maximum frame height in pixels.
    pub max_height: Option<u32>,
    /// Capture every Nth frame from the compositor.
    pub every_nth_frame: Option<u32>,
    /// Target frame rate used when encoding with `ffmpeg`.
    pub fps: u32,
    /// Maximum number of frames retained in memory.
    pub max_frames: usize,
}

impl Default for VideoOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoOptions {
    /// Default options: JPEG quality 80, 15 fps, up to 10,000 frames.
    #[must_use]
    pub fn new() -> Self {
        Self {
            format: ScreencastFormat::Jpeg,
            quality: DEFAULT_QUALITY,
            max_width: None,
            max_height: None,
            every_nth_frame: None,
            fps: DEFAULT_FPS,
            max_frames: DEFAULT_MAX_FRAMES,
        }
    }

    /// Sets the screencast frame image format.
    #[must_use]
    pub fn format(mut self, format: ScreencastFormat) -> Self {
        self.format = format;
        self
    }

    /// Sets JPEG compression quality (`0..=100`).
    #[must_use]
    pub fn quality(mut self, quality: u8) -> Self {
        self.quality = quality.min(100);
        self
    }

    /// Sets the maximum screencast width in pixels.
    #[must_use]
    pub fn max_width(mut self, width: u32) -> Self {
        self.max_width = Some(width);
        self
    }

    /// Sets the maximum screencast height in pixels.
    #[must_use]
    pub fn max_height(mut self, height: u32) -> Self {
        self.max_height = Some(height);
        self
    }

    /// Captures every Nth compositor frame.
    #[must_use]
    pub fn every_nth_frame(mut self, nth: u32) -> Self {
        self.every_nth_frame = Some(nth.max(1));
        self
    }

    /// Sets the output frame rate used when encoding with `ffmpeg`.
    #[must_use]
    pub fn fps(mut self, fps: u32) -> Self {
        self.fps = fps.max(1);
        self
    }

    /// Sets the maximum number of frames buffered in memory.
    #[must_use]
    pub fn max_frames(mut self, max_frames: usize) -> Self {
        self.max_frames = max_frames;
        self
    }
}

/// A single decoded screencast frame captured from CDP.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct VideoFrame {
    /// Raw encoded image bytes (JPEG or PNG).
    pub data: Vec<u8>,
    /// Optional compositor timestamp from `metadata.timestamp`.
    pub timestamp: Option<f64>,
    /// CDP screencast frame session id acknowledged to Chrome.
    pub session_id: i64,
}

/// Captured screencast frames returned by [`VideoRecorder::stop`].
#[derive(Debug, Clone)]
pub struct VideoCapture {
    frames: Vec<VideoFrame>,
    format: ScreencastFormat,
    fps: u32,
}

impl VideoCapture {
    /// All captured frames in arrival order.
    #[must_use]
    pub fn frames(&self) -> &[VideoFrame] {
        &self.frames
    }

    /// Number of captured frames.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Returns `true` when no frames were captured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Writes each captured frame as `frame_000001.<ext>` inside `dir`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if creating `dir` or writing any frame fails.
    pub fn write_frames(&self, dir: impl AsRef<Path>) -> Result<Vec<PathBuf>, SeleniumBaseError> {
        let dir = dir.as_ref();
        std::fs::create_dir_all(dir)?;
        let ext = self.format.extension();
        let mut paths = Vec::with_capacity(self.frames.len());
        for (idx, frame) in self.frames.iter().enumerate() {
            let file = dir.join(format!("frame_{:06}.{ext}", idx + 1));
            std::fs::write(&file, &frame.data)?;
            paths.push(file);
        }
        Ok(paths)
    }

    /// Encodes the captured frames into `output` using `ffmpeg`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if no frames were captured,
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if `ffmpeg` is not installed on `PATH`,
    /// or [`ErrorKind::Io`](crate::ErrorKind::Io) if writing frames or running `ffmpeg` fails.
    pub fn encode(
        &self,
        output: impl AsRef<Path>,
        video_format: VideoFormat,
    ) -> Result<(), SeleniumBaseError> {
        let ffmpeg = which::which("ffmpeg").map_err(|err| {
            SeleniumBaseError::new(
                ErrorKind::Unsupported(
                    "ffmpeg is not installed or not found on PATH; cannot encode video artifact \
                     (frames can still be saved with VideoCapture::write_frames)"
                        .to_owned(),
                ),
                err,
            )
        })?;
        self.encode_with_binary(&ffmpeg, output.as_ref(), video_format)
    }

    /// Encodes captured frames using a specific `ffmpeg` binary path.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if no frames were captured,
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if `ffmpeg_bin` does not exist,
    /// or [`ErrorKind::Io`](crate::ErrorKind::Io) if `ffmpeg` fails.
    pub fn encode_with_binary(
        &self,
        ffmpeg_bin: &Path,
        output: &Path,
        video_format: VideoFormat,
    ) -> Result<(), SeleniumBaseError> {
        if self.frames.is_empty() {
            return Err(SeleniumBaseError::from(ErrorKind::InvalidConfig(
                "no screencast frames captured to encode".to_owned(),
            )));
        }
        if !ffmpeg_bin.exists() {
            return Err(SeleniumBaseError::from(ErrorKind::Unsupported(format!(
                "ffmpeg binary not found at '{}'",
                ffmpeg_bin.display()
            ))));
        }
        let temp_dir = tempfile::tempdir()?;
        self.write_frames(temp_dir.path())?;
        let input_pattern = temp_dir
            .path()
            .join(format!("frame_%06d.{}", self.format.extension()));
        if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut cmd = Command::new(ffmpeg_bin);
        cmd.arg("-y")
            .arg("-framerate")
            .arg(self.fps.to_string())
            .arg("-i")
            .arg(&input_pattern);
        match video_format {
            VideoFormat::Mp4 => {
                cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p"]);
            }
            VideoFormat::Webm => {
                cmd.args(["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "30"]);
            }
        }
        let result = cmd.arg(output).output()?;
        if !result.status.success() {
            let stderr = String::from_utf8_lossy(&result.stderr);
            return Err(SeleniumBaseError::from(ErrorKind::Io(
                std::io::Error::other(format!(
                    "ffmpeg exited with {}: {}",
                    result.status,
                    stderr.trim()
                )),
            )));
        }
        Ok(())
    }
}

/// An active CDP screencast video recording on a [`Page`].
#[derive(Debug)]
pub struct VideoRecorder {
    tab: TabCore,
    frames: Arc<Mutex<Vec<VideoFrame>>>,
    task: Option<JoinHandle<()>>,
    options: VideoOptions,
}

impl Drop for VideoRecorder {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Page {
    /// Starts recording screencast frames using [`VideoOptions::default`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if `Page.startScreencast` fails.
    pub async fn start_video(&self) -> Result<VideoRecorder, SeleniumBaseError> {
        self.start_video_with(VideoOptions::default()).await
    }

    /// Starts recording screencast frames with custom [`VideoOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if `Page.startScreencast` fails.
    pub async fn start_video_with(
        &self,
        options: VideoOptions,
    ) -> Result<VideoRecorder, SeleniumBaseError> {
        let tab = self.core().clone();
        let mut events = tab.events();
        let params = start_screencast_params(&options);
        tab.execute("Page.startScreencast", params).await?;

        let frames = Arc::new(Mutex::new(Vec::new()));
        let task_frames = Arc::clone(&frames);
        let task_tab = tab.clone();
        let max_frames = options.max_frames;

        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                if event.method == "Page.screencastFrame" {
                    handle_screencast_frame(&task_tab, &task_frames, max_frames, event).await;
                }
            }
        });

        Ok(VideoRecorder {
            tab,
            frames,
            task: Some(task),
            options,
        })
    }
}

impl VideoRecorder {
    /// Number of frames captured so far.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        locked(&self.frames).len()
    }

    /// Stops the screencast and returns the captured [`VideoCapture`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if `Page.stopScreencast` fails.
    pub async fn stop(mut self) -> Result<VideoCapture, SeleniumBaseError> {
        self.tab.execute("Page.stopScreencast", json!({})).await?;
        if let Some(task) = self.task.take() {
            task.abort();
            if let Err(err) = task.await
                && !err.is_cancelled()
            {
                tracing::debug!(%err, "screencast listener task exited with error");
            }
        }
        let frames = std::mem::take(&mut *locked(&self.frames));
        Ok(VideoCapture {
            frames,
            format: self.options.format,
            fps: self.options.fps,
        })
    }
}

fn start_screencast_params(options: &VideoOptions) -> Value {
    let mut params = json!({
        "format": options.format.as_cdp_str(),
        "quality": options.quality,
    });
    if let Some(width) = options.max_width {
        params["maxWidth"] = Value::from(width);
    }
    if let Some(height) = options.max_height {
        params["maxHeight"] = Value::from(height);
    }
    if let Some(nth) = options.every_nth_frame {
        params["everyNthFrame"] = Value::from(nth);
    }
    params
}

async fn handle_screencast_frame(
    tab: &TabCore,
    frames: &Arc<Mutex<Vec<VideoFrame>>>,
    max_frames: usize,
    event: CdpEvent,
) {
    let session_id = event.params["sessionId"].as_i64().unwrap_or_default();
    if let Some(encoded) = event.params["data"].as_str()
        && let Ok(data) = base64::engine::general_purpose::STANDARD.decode(encoded)
    {
        let timestamp = event.params["metadata"]["timestamp"].as_f64();
        let mut buf = locked(frames);
        if buf.len() < max_frames {
            buf.push(VideoFrame {
                data,
                timestamp,
                session_id,
            });
        }
    }
    if let Err(error) = tab
        .execute(
            "Page.screencastFrameAck",
            json!({ "sessionId": session_id }),
        )
        .await
    {
        tracing::debug!(%error, session_id, "Page.screencastFrameAck failed");
    }
}

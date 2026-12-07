//! Changed-frame recordings for the labelled corpus.
//!
//! A grind session is mostly static. Recording every 250 ms would store the same
//! panel hundreds of times; recording only *changed* crops keeps a session small
//! and makes review linear. `labels.json` follows the existing convention:
//! `null` is unreviewed, `[]` is reviewed with no new events.

use crate::labels::{LabelFrame, LabelsFile};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local, SecondsFormat};
use image::RgbImage;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use vision_capture::layout::FoundLayout;
use vision_capture::rect::Rect;
use vision_capture::windows::GameWindow;
use vision_pipeline::FeedKind;

#[derive(Debug, Serialize)]
pub struct Recording {
    pub version: u32,
    pub app: String,
    pub created: String,
    pub feed: String,
    pub window: RecordedWindow,
    pub client: RecordedSize,
    pub area: RecordedRect,
    pub layout: Option<RecordedLayout>,
    pub interval_ms: u64,
    pub changed_only: bool,
    pub frames: Vec<RecordedFrame>,
}

#[derive(Debug, Serialize)]
pub struct RecordedWindow {
    pub pid: u32,
    pub exe: String,
    pub title: String,
    pub dpi: u32,
    pub borderless: bool,
}

#[derive(Debug, Serialize, Clone, Copy)]
pub struct RecordedSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Serialize, Clone, Copy)]
pub struct RecordedRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl From<Rect> for RecordedRect {
    fn from(rect: Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RecordedLayout {
    pub path: PathBuf,
    pub ui_scale: f32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Serialize)]
pub struct RecordedFrame {
    pub file: String,
    pub at: String,
    pub mean: f32,
}

pub(crate) fn feed_label(feed: FeedKind) -> &'static str {
    match feed {
        FeedKind::Chat => "chat",
        FeedKind::ItemLog => "item-log",
        FeedKind::RareLog => "rare-log",
    }
}

pub struct Recorder {
    folder: PathBuf,
    frames_folder: PathBuf,
    manifest: Recording,
    last_written: Option<u64>,
    last_write: Option<Instant>,
    interval: Duration,
    baseline_empty: bool,
}

impl Recorder {
    pub fn start(
        folder: impl Into<PathBuf>,
        feed: FeedKind,
        window: &GameWindow,
        area: Rect,
        layout: Option<&FoundLayout>,
        interval: Duration,
    ) -> Result<Self> {
        let folder = folder.into();
        if folder.exists() {
            let mut entries = std::fs::read_dir(&folder)
                .with_context(|| format!("read recording folder {}", folder.display()))?;
            if entries.next().is_some() {
                bail!(
                    "recording folder {} is not empty; choose a new folder so an earlier recording is never overwritten",
                    folder.display()
                );
            }
        }
        let frames_folder = folder.join("frames");
        std::fs::create_dir_all(&frames_folder)?;
        let now: DateTime<Local> = SystemTime::now().into();
        let manifest = Recording {
            version: 1,
            app: format!("bdo-vision-engine {}", env!("CARGO_PKG_VERSION")),
            created: now.to_rfc3339_opts(SecondsFormat::Millis, false),
            feed: feed_label(feed).to_owned(),
            window: RecordedWindow {
                pid: window.pid,
                exe: window.exe.clone(),
                title: window.title.clone(),
                dpi: window.dpi,
                borderless: window.borderless,
            },
            client: RecordedSize {
                width: window.client.width,
                height: window.client.height,
            },
            area: area.into(),
            layout: layout.map(|found| RecordedLayout {
                path: found.path.clone(),
                ui_scale: found.layout.ui_scale,
                width: found.layout.resolution.0,
                height: found.layout.resolution.1,
            }),
            interval_ms: interval.as_millis() as u64,
            changed_only: true,
            frames: Vec::new(),
        };
        let recorder = Self {
            folder,
            frames_folder,
            manifest,
            last_written: None,
            last_write: None,
            interval,
            baseline_empty: false,
        };
        recorder.flush()?;
        Ok(recorder)
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn frame_count(&self) -> usize {
        self.manifest.frames.len()
    }

    /// Mark the first frame as a verified empty baseline. The gate needs a
    /// reviewed `[]`, not an unreviewed `null`, for that frame.
    pub fn confirm_empty_baseline(&mut self) -> Result<()> {
        self.baseline_empty = true;
        self.flush()
    }

    /// Save this crop when it differs from the last saved one. Returns true when
    /// a file was written. A change inside the interval stays pending.
    pub fn observe(&mut self, crop: &RgbImage, captured_at: SystemTime) -> Result<bool> {
        let fingerprint = vision_frame::fingerprint(crop.as_raw());
        if self.last_written == Some(fingerprint) {
            return Ok(false);
        }
        if self
            .last_write
            .is_some_and(|last| last.elapsed() < self.interval)
        {
            return Ok(false);
        }
        let index = self.manifest.frames.len() + 1;
        let name = format!("{index:06}.png");
        let path = self.frames_folder.join(&name);
        image::save_buffer_with_format(
            &path,
            crop.as_raw(),
            crop.width(),
            crop.height(),
            image::ColorType::Rgb8,
            image::ImageFormat::Png,
        )
        .with_context(|| format!("write recording frame {}", path.display()))?;
        let at: DateTime<Local> = captured_at.into();
        self.manifest.frames.push(RecordedFrame {
            file: format!("frames/{name}"),
            at: at.to_rfc3339_opts(SecondsFormat::Millis, false),
            mean: vision_capture::inspect(crop).mean,
        });
        self.last_written = Some(fingerprint);
        self.last_write = Some(Instant::now());
        self.flush()?;
        Ok(true)
    }

    pub fn finish(&self) -> Result<()> {
        self.flush()
    }

    fn flush(&self) -> Result<()> {
        write_json(&self.folder.join("recording.json"), &self.manifest)?;
        let labels = LabelsFile {
            version: 1,
            feed: self.manifest.feed.clone(),
            frames: self
                .manifest
                .frames
                .iter()
                .enumerate()
                .map(|(index, frame)| LabelFrame {
                    file: frame.file.clone(),
                    events: if index == 0 && self.baseline_empty {
                        Some(Vec::new())
                    } else {
                        None
                    },
                })
                .collect(),
        };
        labels.write(&self.folder.join("labels.json"))
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_vec_pretty(value)?)
        .with_context(|| format!("write {}", temporary.display()))?;
    std::fs::rename(&temporary, path).with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    use tempfile::tempdir;

    fn window() -> GameWindow {
        GameWindow {
            hwnd: 1,
            pid: 10,
            exe: "blackdesert64.exe".to_owned(),
            title: "Black Desert".to_owned(),
            client: Rect::new(0, 0, 1920, 1080),
            window: Rect::new(0, 0, 1920, 1080),
            dpi: 96,
            visible: true,
            minimized: false,
            foreground: true,
            borderless: true,
        }
    }

    #[test]
    fn a_still_panel_is_written_once() {
        let folder = tempdir().unwrap();
        let mut recorder = Recorder::start(
            folder.path().join("run"),
            FeedKind::ItemLog,
            &window(),
            Rect::new(10, 10, 350, 300),
            None,
            Duration::ZERO,
        )
        .unwrap();
        let crop = RgbImage::from_pixel(350, 300, Rgb([20, 20, 24]));
        assert!(recorder.observe(&crop, SystemTime::now()).unwrap());
        assert!(!recorder.observe(&crop, SystemTime::now()).unwrap());
        assert_eq!(recorder.frame_count(), 1);

        let mut changed = crop.clone();
        changed.put_pixel(1, 1, Rgb([255, 255, 255]));
        assert!(recorder.observe(&changed, SystemTime::now()).unwrap());
        assert_eq!(recorder.frame_count(), 2);
        recorder.finish().unwrap();

        let labels: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(folder.path().join("run/labels.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(labels["frames"][0]["events"], serde_json::Value::Null);
        let manifest: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(folder.path().join("run/recording.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(manifest["area"]["width"], 350);
        assert_eq!(manifest["frames"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_verified_empty_baseline_is_reviewed() {
        let folder = tempdir().unwrap();
        let mut recorder = Recorder::start(
            folder.path().join("run"),
            FeedKind::ItemLog,
            &window(),
            Rect::new(10, 10, 350, 300),
            None,
            Duration::ZERO,
        )
        .unwrap();
        let crop = RgbImage::from_pixel(350, 300, Rgb([34, 28, 22]));
        recorder.observe(&crop, SystemTime::now()).unwrap();
        recorder.confirm_empty_baseline().unwrap();
        let labels: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(folder.path().join("run/labels.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(labels["frames"][0]["events"], serde_json::json!([]));
    }

    #[test]
    fn a_non_empty_folder_is_never_overwritten() {
        let folder = tempdir().unwrap();
        std::fs::write(folder.path().join("keep.txt"), "mine").unwrap();
        let error = Recorder::start(
            folder.path(),
            FeedKind::ItemLog,
            &window(),
            Rect::new(10, 10, 350, 300),
            None,
            Duration::ZERO,
        )
        .err()
        .unwrap();
        assert!(error.to_string().contains("not empty"));
        assert!(folder.path().join("keep.txt").is_file());
    }
}

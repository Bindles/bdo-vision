//! One owner of a verified live window: geometry, readiness and frames.
//!
//! Both `capture` and `record` use this so they agree on the window, the saved
//! layout, foreground gating and what "paused" means.

use anyhow::{Context, Result, bail};
use std::time::{Duration, Instant};
use vision_capture::layout::{FeedArea, FoundLayout, find_saved_layout};
use vision_capture::rect::Rect;
use vision_capture::windows::{
    CapturedFrame, GameWindow, Readiness, WindowCapture, find_game_windows, readiness,
    select_game_window,
};
use vision_pipeline::FeedKind;

pub enum LiveTick {
    Frame(CapturedFrame),
    Paused(Readiness),
    Closed,
    Idle,
}

pub struct LiveSetup {
    pub window: GameWindow,
    pub capture: WindowCapture,
    pub region: Rect,
    pub layout: Option<FoundLayout>,
    pub area: FeedArea,
    auto_region: bool,
    full_client: bool,
    require_foreground: bool,
    last_window_check: Instant,
    last_layout_check: Instant,
    last_layout_notice: Option<String>,
}

impl LiveSetup {
    pub fn open(
        feed: FeedKind,
        explicit_region: Option<Rect>,
        require_foreground: bool,
    ) -> Result<Self> {
        let windows = find_game_windows();
        let window = select_game_window(&windows)
            .cloned()
            .context(
                "BDO is not running (no verified Black Desert client window). Start the game in borderless or windowed mode and enter the world.",
            )?;
        if !window.visible || window.minimized {
            bail!(
                "the BDO window is {}. Restore it, keep it visible, and try again.",
                if window.minimized {
                    "minimized"
                } else {
                    "hidden"
                }
            );
        }
        let area = feed_area(feed);
        let (region, layout) = match explicit_region {
            Some(region) => {
                region
                    .clamp_to(window.client.width, window.client.height)
                    .with_context(|| {
                        format!(
                            "the capture area {region} is outside the {}×{} BDO client",
                            window.client.width, window.client.height
                        )
                    })?;
                (region, None)
            }
            None => {
                let found = find_saved_layout((window.client.width, window.client.height), None)
                    .with_context(|| {
                        "cannot find the capture area in BDO's saved UI layout; save your UI in game (Edit UI) or pass --region x,y,width,height"
                    })?;
                let region = found.layout.feed(area).with_context(|| {
                    let notes = if found.layout.notes.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", found.layout.notes.join("; "))
                    };
                    format!(
                        "the saved BDO layout has no {}; save your UI in game or pass --region{notes}",
                        area.label()
                    )
                })?;
                (region, Some(found))
            }
        };
        let capture = WindowCapture::open(&window)?;
        Ok(Self {
            window,
            capture,
            region,
            layout,
            area,
            auto_region: explicit_region.is_none(),
            full_client: false,
            require_foreground,
            last_window_check: Instant::now(),
            last_layout_check: Instant::now(),
            last_layout_notice: None,
        })
    }

    /// A capture of the whole verified client viewport. Tool labels are not a
    /// saved feed panel, so the caller either reads this whole frame or passes
    /// an explicit `--tool-region`; no feed layout is consulted.
    pub fn open_viewport(require_foreground: bool) -> Result<Self> {
        let windows = find_game_windows();
        let window = select_game_window(&windows)
            .cloned()
            .context(
                "BDO is not running (no verified Black Desert client window). Start the game in borderless or windowed mode and enter the world.",
            )?;
        if !window.visible || window.minimized {
            bail!(
                "the BDO window is {}. Restore it, keep it visible, and try again.",
                if window.minimized {
                    "minimized"
                } else {
                    "hidden"
                }
            );
        }
        let region = window.viewport();
        let capture = WindowCapture::open(&window)?;
        Ok(Self {
            window,
            capture,
            region,
            layout: None,
            area: FeedArea::ItemLog,
            auto_region: false,
            full_client: true,
            require_foreground,
            last_window_check: Instant::now(),
            last_layout_check: Instant::now(),
            last_layout_notice: None,
        })
    }

    /// A short, user-facing description of where pixels come from.
    pub fn area_description(&self) -> String {
        if self.full_client {
            return format!("{} · full BDO client", self.region);
        }
        match &self.layout {
            Some(found) => format!(
                "{} · saved UI layout · scale {}",
                self.region, found.layout.ui_scale
            ),
            None => format!("{} · explicit --region", self.region),
        }
    }

    /// Poll readiness and one frame. The window is re-verified periodically, so
    /// a closed game or a covered client is reported instead of read.
    pub fn tick(&mut self) -> Result<LiveTick> {
        if self.last_window_check.elapsed() >= Duration::from_millis(250) {
            self.last_window_check = Instant::now();
            let Some(current) = self.window.refresh() else {
                return Ok(LiveTick::Closed);
            };
            let resized = current.client.width != self.window.client.width
                || current.client.height != self.window.client.height;
            self.window = current;
            if resized {
                if self.full_client {
                    self.region = self.window.viewport();
                } else if self.auto_region {
                    self.last_layout_check = Instant::now() - Duration::from_secs(10);
                } else if self
                    .region
                    .clamp_to(self.window.client.width, self.window.client.height)
                    .is_none()
                {
                    bail!(
                        "the BDO client was resized to {}×{}; the explicit capture area {} no longer fits",
                        self.window.client.width,
                        self.window.client.height,
                        self.region
                    );
                }
            }
        }
        let state = readiness(&self.window, self.region, self.require_foreground);
        if state != Readiness::Ready {
            return Ok(LiveTick::Paused(state));
        }
        match self.capture.next_frame(Duration::from_millis(30))? {
            Some(frame) => Ok(LiveTick::Frame(frame)),
            None => Ok(LiveTick::Idle),
        }
    }

    /// Follow the saved layout when the panel moves. Returns a message only
    /// when something the user should know changed.
    pub fn maybe_refresh_region(&mut self) -> Option<String> {
        if self.full_client
            || !self.auto_region
            || self.last_layout_check.elapsed() < Duration::from_secs(2)
        {
            return None;
        }
        self.last_layout_check = Instant::now();
        let client = (self.window.client.width, self.window.client.height);
        match find_saved_layout(client, None) {
            Ok(found) => {
                self.last_layout_notice = None;
                self.layout = Some(found.clone());
                let region = found.layout.feed(self.area)?;
                if region != self.region {
                    self.region = region;
                    return Some(format!(
                        "saved layout moved; now reading {} at {}",
                        self.area.label(),
                        region
                    ));
                }
                None
            }
            Err(error) => {
                // Keep the last known-good region. BDO may be mid-save; only
                // report a new failure once.
                let message = error.to_string();
                if self.last_layout_notice.as_deref() == Some(message.as_str()) {
                    None
                } else {
                    self.last_layout_notice = Some(message.clone());
                    Some(format!("keeping the last capture area ({message})"))
                }
            }
        }
    }
}

pub fn feed_area(feed: FeedKind) -> FeedArea {
    match feed {
        FeedKind::Chat => FeedArea::TextFeed,
        FeedKind::ItemLog => FeedArea::ItemLog,
        FeedKind::RareLog => FeedArea::RareLog,
    }
}

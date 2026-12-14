//! User-operated tooltip sweep. Sampling is short, bounded and read-only; the
//! reader never moves the pointer or sends input.

use crate::gear::{GearItem, recognize_image};
use crate::parallel::ordered;
use crate::{Error, Result};
use image::{DynamicImage, GrayImage, imageops};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use vision_capture::rect::Rect;
use vision_capture::windows::{
    Readiness, WindowCapture, cursor_position, find_game_windows, readiness, region_uncovered,
    select_game_window,
};

/// `gear_sweep.tooltip_box`: retain a complete header near an edge.
pub fn tooltip_box(client: Rect, point: (i32, i32)) -> Option<Rect> {
    let width = client.width.min(1280);
    let height = client.height.min(1440);
    if width < 50 || height < 50 {
        return None;
    }
    let left = (point.0 - width as i32 / 2).clamp(0, (client.width - width) as i32);
    let top = (point.1 - height as i32 / 2).clamp(0, (client.height - height) as i32);
    Some(Rect::new(left, top, width, height))
}

fn sleep_stop(stop: &AtomicBool, duration: Duration) -> bool {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        if stop.load(Ordering::SeqCst) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    stop.load(Ordering::SeqCst)
}

/// Add one recognized candidate unless the same item and label were already
/// seen within 28 px. The list is a review aid, so it stops at 32 entries.
fn merge_candidate(found: &mut Vec<Value>, candidate: &Value, point: (i32, i32)) {
    let label = candidate
        .get("enhancement")
        .and_then(|value| value.get("label"))
        .and_then(Value::as_str);
    let duplicate = found.iter().any(|old| {
        old.get("id") == candidate.get("id")
            && old
                .get("enhancement")
                .and_then(|value| value.get("label"))
                .and_then(Value::as_str)
                == label
            && old
                .get("hover")
                .and_then(Value::as_array)
                .is_some_and(|hover| {
                    hover
                        .first()
                        .and_then(Value::as_i64)
                        .is_some_and(|x| (x - i64::from(point.0)).abs() < 28)
                        && hover
                            .get(1)
                            .and_then(Value::as_i64)
                            .is_some_and(|y| (y - i64::from(point.1)).abs() < 28)
                })
    });
    if !duplicate && found.len() < 32 {
        let mut value = candidate.clone();
        value["hover"] = json!([point.0, point.1]);
        found.push(value);
    }
}

/// Split the captured frames into bounded OCR batches. Results are merged in
/// frame order, so a batch can fail without reordering earlier evidence.
fn chunk_ranges(total: usize, size: usize) -> Vec<std::ops::Range<usize>> {
    let size = size.max(1);
    (0..total)
        .step_by(size)
        .map(|start| start..(start + size).min(total))
        .collect()
}

/// One worker per three cores, capped at four, so a frame with two focused
/// passes cannot start more OCR children than the host can run.
fn worker_count(available: usize) -> usize {
    (available / 3).clamp(1, 4)
}

pub fn tooltip_sweep(
    catalog: &[GearItem],
    executable: &Path,
    stop: &AtomicBool,
    mut update: impl FnMut(&str, &str, usize, usize),
) -> Result<Value> {
    update(
        "waiting",
        "Bring BDO to the front with equipment open. Sampling starts in 3 seconds.",
        0,
        0,
    );
    if sleep_stop(stop, Duration::from_secs(3)) {
        return Err(Error::unavailable("Import cancelled"));
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    let window = loop {
        if stop.load(Ordering::SeqCst) {
            return Err(Error::unavailable("Import cancelled"));
        }
        if let Some(window) = select_game_window(&find_game_windows()).cloned()
            && readiness(&window, window.viewport(), true) == Readiness::Ready
        {
            break window;
        }
        if Instant::now() >= deadline {
            return Err(Error::unavailable(
                "BDO was not brought to the front. Try again with equipment open.",
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut capture = WindowCapture::open(&window)
        .map_err(|error| Error::unavailable(format!("BDO capture unavailable: {error}")))?;
    update(
        "capturing",
        "Move clockwise over gear now. Pause briefly on each item.",
        0,
        0,
    );

    let mut frames: Vec<(GrayImage, (i32, i32))> = Vec::new();
    let started = Instant::now();
    for index in 0..12 {
        let target = started + Duration::from_millis(index * 250);
        if sleep_stop(stop, target.saturating_duration_since(Instant::now())) {
            return Err(Error::unavailable("Import cancelled"));
        }
        let Some(refreshed) = window.refresh() else {
            break;
        };
        if !refreshed.foreground {
            break;
        }
        let Some(point) = cursor_position() else {
            continue;
        };
        let width_scale = if refreshed.client.width == 0 {
            1.0
        } else {
            f64::from(capture.size().0) / f64::from(refreshed.client.width)
        };
        let height_scale = if refreshed.client.height == 0 {
            1.0
        } else {
            f64::from(capture.size().1) / f64::from(refreshed.client.height)
        };
        let client_relative = (point.0 - refreshed.client.x, point.1 - refreshed.client.y);
        let Some(client_region) = tooltip_box(refreshed.client, client_relative) else {
            continue;
        };
        if !region_uncovered(&refreshed, client_region) {
            continue;
        }
        let relative = (
            (f64::from(client_relative.0) * width_scale) as i32,
            (f64::from(client_relative.1) * height_scale) as i32,
        );
        let frame = match capture.next_frame(Duration::from_millis(240)) {
            Ok(Some(frame)) => frame,
            Ok(None) => continue,
            Err(error) => return Err(Error::unavailable(format!("BDO capture failed: {error}"))),
        };
        let Some(region) = tooltip_box(
            Rect::new(0, 0, frame.image.width(), frame.image.height()),
            relative,
        ) else {
            continue;
        };
        let crop = region
            .crop(&frame.image)
            .map_err(|_| Error::invalid("The tooltip area is outside the BDO client"))?;
        let gray = imageops::grayscale(&crop);
        if let Some(last) = frames.last_mut()
            && (last.1.0 - point.0).abs() < 18
            && (last.1.1 - point.1).abs() < 18
        {
            *last = (gray, point);
        } else {
            frames.push((gray, point));
        }
        update(
            "capturing",
            "Tooltip sweep in progress · move clockwise",
            frames.len(),
            frames.len(),
        );
    }
    if frames.is_empty() {
        return Err(Error::unavailable("No visible game tooltips captured"));
    }

    let total = frames.len();
    let mut found: Vec<Value> = Vec::new();
    let mut texts = Vec::new();
    let workers = worker_count(std::thread::available_parallelism().map_or(1, |value| value.get()));
    let mut slots: Vec<Option<(GrayImage, (i32, i32))>> = frames.into_iter().map(Some).collect();
    let mut processed = 0;
    for range in chunk_ranges(total, workers) {
        if stop.load(Ordering::SeqCst) {
            return Err(Error::unavailable("Import cancelled"));
        }
        let first = processed + 1;
        let last = processed + range.len();
        let message = if first == last {
            format!("Reading tooltip {first} of {total}")
        } else {
            format!("Reading tooltips {first}–{last} of {total}")
        };
        update("reading", &message, total, processed);
        let chunk: Vec<(GrayImage, (i32, i32))> =
            slots[range].iter_mut().filter_map(Option::take).collect();
        let reports = ordered(chunk, |(gray, point)| {
            if stop.load(Ordering::SeqCst) {
                return Err(Error::unavailable("Import cancelled"));
            }
            recognize_image(&DynamicImage::ImageLuma8(gray), catalog, executable)
                .map(|report| (report, point))
        })?;
        if stop.load(Ordering::SeqCst) {
            return Err(Error::unavailable("Import cancelled"));
        }
        let count = reports.len();
        for (report, point) in reports {
            if let Some(text) = report.get("text").and_then(Value::as_str) {
                texts.push(text.to_owned());
            }
            if let Some(candidates) = report.get("candidates").and_then(Value::as_array) {
                for candidate in candidates {
                    merge_candidate(&mut found, candidate, point);
                }
            }
        }
        processed += count;
    }
    Ok(json!({
        "candidates": found,
        "stats": {},
        "text": texts.join("\n").chars().take(16_000).collect::<String>(),
        "notice": "Review slot and enhancement before applying. A fast sweep may miss tooltips that did not finish appearing; repeat for remaining items.",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_box_never_leaves_the_client() {
        let client = Rect::new(100, 50, 1920, 1080);
        let left = tooltip_box(client, (-100, -100)).unwrap();
        assert_eq!((left.x, left.y), (0, 0));
        let right = tooltip_box(client, (10_000, 10_000)).unwrap();
        assert_eq!((right.x, right.y), (640, 0));
        assert_eq!(right.width, 1280);
        assert_eq!(right.height, 1080);
    }

    #[test]
    fn chunk_ranges_cover_every_frame_once() {
        assert!(chunk_ranges(0, 4).is_empty());
        assert_eq!(chunk_ranges(1, 4), vec![0..1]);
        assert_eq!(chunk_ranges(4, 4), vec![0..4]);
        assert_eq!(chunk_ranges(12, 4), vec![0..4, 4..8, 8..12]);
        assert_eq!(chunk_ranges(10, 3), vec![0..3, 3..6, 6..9, 9..10]);
        assert_eq!(chunk_ranges(2, 0), vec![0..1, 1..2]);
    }

    #[test]
    fn worker_count_leaves_room_for_focused_passes() {
        assert_eq!(worker_count(1), 1);
        assert_eq!(worker_count(3), 1);
        assert_eq!(worker_count(4), 1);
        assert_eq!(worker_count(8), 2);
        assert_eq!(worker_count(12), 4);
        assert_eq!(worker_count(64), 4);
    }

    fn candidate(id: i64, label: &str) -> Value {
        json!({"id": id, "enhancement": {"label": label}})
    }

    #[test]
    fn merge_keeps_near_duplicates_out_and_far_ones_in() {
        let mut found = Vec::new();
        merge_candidate(&mut found, &candidate(1, "PEN"), (10, 10));
        merge_candidate(&mut found, &candidate(1, "PEN"), (20, 20));
        assert_eq!(found.len(), 1);
        merge_candidate(&mut found, &candidate(1, "PEN"), (100, 10));
        assert_eq!(found.len(), 2);
        merge_candidate(&mut found, &candidate(1, "TET"), (10, 10));
        assert_eq!(found.len(), 3);
        assert_eq!(found[0]["hover"], json!([10, 10]));
    }

    #[test]
    fn merge_stops_at_thirty_two_candidates() {
        let mut found = Vec::new();
        for id in 0..40 {
            merge_candidate(&mut found, &candidate(id, "PEN"), (0, 0));
        }
        assert_eq!(found.len(), 32);
    }
}

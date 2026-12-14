//! Bounded horizontal line segmentation for a detected text band.
//!
//! The Rust reader has a recogniser but no text detector. `detect_bands` finds
//! vertical text runs; this splits a run at its horizontal whitespace so the
//! recogniser sees one label-sized line instead of the whole 1920 px HUD row.

use image::RgbImage;

/// A line wider than this is UI furniture or a merged HUD row, not a tool
/// label. Translating it into a 48 px recogniser input would be unreadable, so
/// it is ignored rather than treated as evidence.
const MAX_LINE_WIDTH: u32 = 1_400;
const MIN_LINE_WIDTH: u32 = 20;

#[derive(Debug, Clone, Default)]
pub struct SegmentSet {
    pub images: Vec<RgbImage>,
    /// The caller's segment cap was reached; no reading may be accepted from
    /// this frame.
    pub truncated: bool,
}

/// Split a band at runs of blank columns.
///
/// A word gap stays inside one segment; a HUD gap splits it. The returned crops
/// are full-height, padded by three pixels of the original background so the
/// recogniser keeps glyph edges.
pub fn segment_band(band: &RgbImage, limit: usize) -> SegmentSet {
    let (width, height) = band.dimensions();
    if width < MIN_LINE_WIDTH || height < 5 || limit == 0 {
        return SegmentSet::default();
    }
    let mut histogram = [0u32; 256];
    for pixel in band.pixels() {
        histogram[luma(pixel.0) as usize] += 1;
    }
    let background = histogram
        .iter()
        .enumerate()
        .max_by_key(|(_, count)| **count)
        .map(|(value, _)| value as i32)
        .unwrap_or(0);
    let mut inked = vec![false; width as usize];
    for (x, _y, pixel) in band.enumerate_pixels() {
        if (i32::from(luma(pixel.0)) - background).abs() > 22 {
            inked[x as usize] = true;
        }
    }

    let gap_limit = i64::from((height * 3 / 4).clamp(10, 32));
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut start: Option<u32> = None;
    let mut blank = 0i64;
    for (x, &has_ink) in inked.iter().enumerate() {
        let x = x as u32;
        if has_ink {
            start.get_or_insert(x);
            blank = 0;
        } else if let Some(first) = start {
            blank += 1;
            if blank > gap_limit {
                let end = x - (blank as u32);
                if end > first {
                    runs.push((first, end));
                }
                start = None;
                blank = 0;
            }
        }
    }
    if let Some(first) = start {
        runs.push((first, width));
    }

    let mut segments = SegmentSet::default();
    for (first, last) in runs {
        let padded_first = first.saturating_sub(3);
        let padded_last = (last + 3).min(width);
        let run_width = padded_last - padded_first;
        if run_width < MIN_LINE_WIDTH {
            continue;
        }
        if run_width > MAX_LINE_WIDTH {
            continue;
        }
        if segments.images.len() >= limit {
            segments.truncated = true;
            break;
        }
        segments
            .images
            .push(image::imageops::crop_imm(band, padded_first, 0, run_width, height).to_image());
    }
    segments
}

fn luma(pixel: [u8; 3]) -> u8 {
    ((u32::from(pixel[0]) * 54 + u32::from(pixel[1]) * 183 + u32::from(pixel[2]) * 19) >> 8) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn blank(width: u32, height: u32) -> RgbImage {
        RgbImage::from_pixel(width, height, Rgb([0, 0, 0]))
    }

    fn paint(image: &mut RgbImage, left: u32, right: u32) {
        for y in 4..image.height() - 4 {
            for x in left..right {
                image.put_pixel(x, y, Rgb([255, 255, 255]));
            }
        }
    }

    #[test]
    fn a_hud_gap_splits_two_labels() {
        let mut band = blank(300, 24);
        paint(&mut band, 20, 80);
        paint(&mut band, 150, 220);
        let segments = segment_band(&band, 16);
        assert_eq!(segments.images.len(), 2);
        assert!(!segments.truncated);
    }

    #[test]
    fn a_word_gap_stays_one_label() {
        let mut band = blank(300, 24);
        paint(&mut band, 20, 80);
        paint(&mut band, 92, 160);
        let segments = segment_band(&band, 16);
        assert_eq!(segments.images.len(), 1);
    }

    #[test]
    fn the_limit_is_reported_not_silently_dropped() {
        let mut band = blank(600, 24);
        paint(&mut band, 20, 80);
        paint(&mut band, 200, 260);
        paint(&mut band, 400, 460);
        let segments = segment_band(&band, 2);
        assert_eq!(segments.images.len(), 2);
        assert!(segments.truncated);
    }

    #[test]
    fn tiny_marks_and_oversized_runs_are_ignored() {
        let mut band = blank(1_600, 24);
        paint(&mut band, 10, 20);
        let segments = segment_band(&band, 16);
        assert!(segments.images.is_empty());
        paint(&mut band, 100, 1_550);
        let segments = segment_band(&band, 16);
        assert!(segments.images.is_empty());
    }

    #[test]
    fn an_empty_band_has_no_segments() {
        let band = blank(300, 24);
        assert!(segment_band(&band, 16).images.is_empty());
    }
}

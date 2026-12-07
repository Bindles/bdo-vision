//! Cheap frame sanity checks: a black or frozen capture must never reach OCR.
//!
//! A missed read stays unknown. Recognising a black frame would create holes in
//! the evidence baseline and can make the next real frame look like a scroll.

use image::RgbImage;

/// Signal-level facts about one captured frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameQuality {
    /// Mean luma over a sparse grid, 0–255.
    pub mean: f32,
    /// Largest channel value seen on the grid.
    pub peak: u8,
    /// Fraction of sampled pixels at or above luma 64.
    pub lit: f32,
}

impl FrameQuality {
    /// True when the capture is effectively black. A game panel always draws a
    /// background; an all-black frame means WGC has no content yet.
    pub fn is_black(self) -> bool {
        self.peak < 8
    }

    /// True when the frame has no usable contrast at all: a stalled surface or
    /// a uniform fill. The game's UI always has some text or border.
    pub fn is_flat(self) -> bool {
        self.lit < 0.0005 && self.mean < 6.0
    }
}

/// Measure a frame on a sparse grid. Sampling keeps this well under a
/// millisecond even for a 4K client.
pub fn inspect(frame: &RgbImage) -> FrameQuality {
    let (width, height) = frame.dimensions();
    if width == 0 || height == 0 {
        return FrameQuality {
            mean: 0.0,
            peak: 0,
            lit: 0.0,
        };
    }
    let step_x = (width / 96).max(1);
    let step_y = (height / 72).max(1);
    let mut total = 0f64;
    let mut peak = 0u8;
    let mut lit = 0usize;
    let mut samples = 0usize;
    let mut y = 0;
    while y < height {
        let mut x = 0;
        while x < width {
            let pixel = frame.get_pixel(x, y);
            let luma = 0.2126 * f32::from(pixel[0])
                + 0.7152 * f32::from(pixel[1])
                + 0.0722 * f32::from(pixel[2]);
            total += f64::from(luma);
            peak = peak.max(pixel[0].max(pixel[1]).max(pixel[2]));
            if luma >= 64.0 {
                lit += 1;
            }
            samples += 1;
            x += step_x;
        }
        y += step_y;
    }
    let samples = samples.max(1);
    FrameQuality {
        mean: (total / samples as f64) as f32,
        peak,
        lit: lit as f32 / samples as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn a_black_frame_is_black() {
        let frame = RgbImage::new(320, 200);
        let quality = inspect(&frame);
        assert!(quality.is_black());
        assert!(quality.is_flat());
    }

    #[test]
    fn a_ui_like_frame_is_not_black() {
        let mut frame = RgbImage::from_pixel(320, 200, Rgb([20, 18, 24]));
        for y in 40..60 {
            for x in 20..280 {
                frame.put_pixel(x, y, Rgb([230, 230, 230]));
            }
        }
        let quality = inspect(&frame);
        assert!(!quality.is_black());
        assert!(!quality.is_flat());
        assert!(quality.lit > 0.02);
        assert!(quality.mean > 10.0);
    }

    #[test]
    fn an_empty_panel_is_not_treated_as_a_capture_failure() {
        let frame = RgbImage::from_pixel(320, 200, Rgb([34, 28, 22]));
        let quality = inspect(&frame);
        assert!(!quality.is_black(), "a visible empty panel is real content");
    }
}

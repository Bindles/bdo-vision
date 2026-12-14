//! The explicit CP HUD snapshot: a small strip, two OCR passes, exact
//! agreement, and a fresh foreground/geometry check after recognition.

use crate::parallel::ordered;
use crate::tesseract;
use crate::{Error, Result};
use image::{DynamicImage, GrayImage, RgbImage, imageops};
use regex::Regex;
use std::path::Path;
use std::time::{Duration, Instant};
use vision_capture::rect::Rect;
use vision_capture::windows::{
    Readiness, WindowCapture, find_game_windows, readiness, region_uncovered, select_game_window,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpValues {
    pub cp: u16,
    pub percent: f64,
    pub unused: u16,
}

#[derive(Debug, Clone)]
pub struct CpOutcome {
    pub values: Option<CpValues>,
    pub diagnostic: String,
}

/// Parse only the complete `unused / total (percent%)` HUD group. More than one
/// distinct group is ambiguous and therefore no reading.
pub fn parse_hud(text: &str) -> Option<CpValues> {
    static PATTERN: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(
            r"(?P<free>\d{1,3})\s*/\s*(?P<cp>\d{1,3})\s*\(\s*(?P<pct>\d{1,2}[.,]\d{2})\s*%\s*\)",
        )
        .expect("static CP HUD pattern")
    });
    let bounded = text.chars().take(5000).collect::<String>();
    let mut found = Vec::new();
    for capture in pattern.captures_iter(&bounded) {
        // Python uses `(?<![\d./])`. The regex crate has no lookbehind, so
        // reject a match that starts inside a longer number manually. This
        // also keeps back-to-back groups visible as separate matches.
        let Some(whole) = capture.get(0) else {
            continue;
        };
        if bounded[..whole.start()]
            .chars()
            .next_back()
            .is_some_and(|previous| previous.is_ascii_digit() || matches!(previous, '.' | '/'))
        {
            continue;
        }
        let (Ok(free), Ok(cp), Ok(percent)) = (
            capture["free"].parse::<u16>(),
            capture["cp"].parse::<u16>(),
            capture["pct"].replace(',', ".").parse::<f64>(),
        ) else {
            continue;
        };
        if free <= cp && cp <= 599 && (0.0..100.0).contains(&percent) {
            let value = CpValues {
                cp,
                percent,
                unused: free,
            };
            if !found.contains(&value) {
                found.push(value);
            }
        }
    }
    (found.len() == 1).then(|| found[0])
}

pub fn agreement(first: &str, second: &str) -> Option<CpValues> {
    let first = parse_hud(first)?;
    let second = parse_hud(second)?;
    (first == second).then_some(first)
}

/// The accepted `/cp-reading` shape. Values are only present here after two
/// OCR passes agree; the bridge never calls this for a missed read.
pub fn accepted_reading(
    request_id: &str,
    values: &CpValues,
    diagnostic: &str,
    at: f64,
) -> serde_json::Value {
    serde_json::json!({
        "stage": "accepted",
        "requestId": request_id,
        "at": at,
        "cp": values.cp,
        "percent": values.percent,
        "unused": values.unused,
        "message": "Accepted: two HUD passes agree. Last seen CP only; inventory counts are unchanged.",
        "diagnostic": diagnostic.chars().take(800).collect::<String>(),
    })
}

fn autocontrast(gray: &GrayImage) -> GrayImage {
    let mut low = 255u8;
    let mut high = 0u8;
    for pixel in gray.pixels() {
        low = low.min(pixel[0]);
        high = high.max(pixel[0]);
    }
    if high <= low {
        return gray.clone();
    }
    // Only 256 input values reach the mapping, so a lookup table is exact and
    // removes a float divide from every pixel of the HUD strip.
    let span = u32::from(high - low);
    let mut table = [0u8; 256];
    for (value, mapped) in table.iter_mut().enumerate() {
        let offset = (value as u32).saturating_sub(u32::from(low));
        *mapped = ((offset * 255) / span).min(255) as u8;
    }
    let mut out = gray.clone();
    for pixel in out.pixels_mut() {
        pixel[0] = table[pixel[0] as usize];
    }
    out
}

fn threshold(gray: &GrayImage) -> GrayImage {
    GrayImage::from_fn(gray.width(), gray.height(), |x, y| {
        image::Luma([if gray.get_pixel(x, y)[0] >= 185 {
            0
        } else {
            255
        }])
    })
}

fn upscale(gray: &GrayImage) -> GrayImage {
    imageops::resize(
        gray,
        gray.width().saturating_mul(2),
        gray.height().saturating_mul(2),
        imageops::FilterType::Lanczos3,
    )
}

/// Read a bounded CP strip. The caller is responsible for the crop; this
/// function refuses anything larger than the documented HUD box.
pub fn read_image(image: &RgbImage, executable: &Path) -> Result<CpOutcome> {
    if image.width() > 1600 || image.height() > 180 || image.width() * image.height() > 240_000 {
        return Err(Error::invalid("CP reader requires a small HUD strip"));
    }
    if image.width() < 10 || image.height() < 5 {
        return Err(Error::invalid("CP reader requires a small HUD strip"));
    }
    let gray = autocontrast(&imageops::grayscale(image));
    let variants = vec![gray.clone(), threshold(&gray)];
    let texts = ordered(variants, |variant| {
        tesseract::run(
            executable,
            &DynamicImage::ImageLuma8(upscale(&variant)),
            6,
            false,
            Duration::from_millis(2500),
        )
    })?;
    let result = agreement(&texts[0], &texts[1]);
    let diagnostic = format!(
        "PASS 1\n{}\nPASS 2\n{}\nAgreement: {:?}",
        texts[0], texts[1], result
    );
    Ok(CpOutcome {
        values: result,
        diagnostic,
    })
}

/// `hud_box` from the Python reader: the default HUD CP group only.
pub fn hud_box(bounds: Rect) -> Option<Rect> {
    if bounds.width < 40 || bounds.height < 40 {
        return None;
    }
    let width = bounds.width as f64;
    let height = bounds.height as f64;
    let left = (width * 0.167).round() as i64;
    let top = (height * 0.003).round() as i64;
    let right = (width * 0.26).round() as i64;
    let bottom = (height * 0.035).round() as i64;
    let width = u32::try_from((right - left).max(8)).ok()?;
    let height = u32::try_from((bottom - top).max(8)).ok()?;
    let rect = Rect::new(
        i32::try_from(left).ok()?,
        i32::try_from(top).ok()?,
        width,
        height,
    );
    (rect.right() <= i64::from(bounds.width) && rect.bottom() <= i64::from(bounds.height))
        .then_some(rect)
}

fn frame_for(capture: &mut WindowCapture) -> Result<vision_capture::windows::CapturedFrame> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(frame) = capture
            .next_frame(Duration::from_millis(100))
            .map_err(|error| Error::unavailable(error.to_string()))?
        {
            return Ok(frame);
        }
        if Instant::now() >= deadline {
            return Err(Error::unavailable(
                "BDO produced no capturable frame; use borderless or windowed mode",
            ));
        }
    }
}

/// Capture the default CP strip from the verified foreground BDO client. A
/// focus or geometry change during recognition invalidates the result.
pub fn capture_once(executable: &Path) -> Result<CpOutcome> {
    let windows = find_game_windows();
    let Some(window) = select_game_window(&windows).cloned() else {
        return Err(Error::invalid(
            "Bring BDO to the front with the CP HUD visible, then request another snapshot",
        ));
    };
    let state = readiness(&window, window.viewport(), true);
    if state != Readiness::Ready {
        return Err(Error::invalid(format!(
            "{}; bring BDO to the front with the CP HUD visible",
            state.message()
        )));
    }
    let Some(client_hud) = hud_box(window.viewport()) else {
        return Err(Error::invalid(
            "BDO's client is too small for the default CP HUD box",
        ));
    };
    if !region_uncovered(&window, client_hud) {
        return Err(Error::invalid(
            "The CP HUD is covered; move other windows aside and try again",
        ));
    }
    let before = window.clone();
    let mut capture = WindowCapture::open(&window)
        .map_err(|error| Error::unavailable(format!("BDO capture unavailable: {error}")))?;
    let frame = frame_for(&mut capture)?;
    let Some(region) = hud_box(Rect::new(0, 0, frame.image.width(), frame.image.height())) else {
        return Err(Error::invalid(
            "BDO's client is too small for the default CP HUD box",
        ));
    };
    let crop = region
        .crop(&frame.image)
        .map_err(|_| Error::invalid("The CP HUD is outside the captured BDO client"))?;
    let outcome = read_image(&crop, executable)?;
    let Some(after) = before.refresh() else {
        return Err(Error::invalid(
            "BDO closed during the read; values preserved",
        ));
    };
    if !after.foreground || after.client != before.client {
        return Err(Error::invalid(
            "BDO moved or lost focus during the read; values preserved",
        ));
    }
    if !region_uncovered(&after, client_hud) {
        return Err(Error::invalid(
            "The CP HUD became covered during the read; values preserved",
        ));
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_unambiguous_group_is_accepted() {
        assert_eq!(
            parse_hud("CP 431 / 490 (88.00%)"),
            Some(CpValues {
                cp: 490,
                percent: 88.0,
                unused: 431
            })
        );
        assert_eq!(
            parse_hud("431 / 490 (88,50 %)"),
            Some(CpValues {
                cp: 490,
                percent: 88.5,
                unused: 431
            })
        );
        assert_eq!(
            parse_hud("431 / 490 (88.00%) 431 / 490 (88.00%)"),
            Some(CpValues {
                cp: 490,
                percent: 88.0,
                unused: 431
            })
        );
        assert_eq!(parse_hud("431 / 490 (88.00%) 400 / 490 (81.63%)"), None);
        assert_eq!(parse_hud("431 / 490 (88.00%)400 / 490 (81.63%)"), None);
        assert_eq!(
            parse_hud("431 / 490 (88.00%)431 / 490 (88.00%)"),
            Some(CpValues {
                cp: 490,
                percent: 88.0,
                unused: 431
            })
        );
        assert_eq!(parse_hud("1431 / 490 (88.00%)"), None);
        assert_eq!(parse_hud("431 / 490"), None);
        assert_eq!(parse_hud("600 / 490 (88.00%)"), None);
    }

    #[test]
    fn accepted_synthetic_reading_has_the_route_shape() {
        let values = CpValues {
            cp: 490,
            percent: 88.0,
            unused: 431,
        };
        let reading = accepted_reading("request-1", &values, "two HUD passes agree", 42.5);
        assert_eq!(reading["stage"], "accepted");
        assert_eq!(reading["requestId"], "request-1");
        assert_eq!(reading["cp"], 490);
        assert_eq!(reading["percent"], 88.0);
        assert_eq!(reading["unused"], 431);
        assert_eq!(reading["at"], 42.5);
        assert!(
            reading["message"]
                .as_str()
                .unwrap()
                .contains("two HUD passes agree")
        );
    }

    #[test]
    fn agreement_requires_exactly_the_same_values() {
        assert_eq!(
            agreement("1 / 490 (10.00%)", "1 / 490 (10,00%)"),
            Some(CpValues {
                cp: 490,
                percent: 10.0,
                unused: 1
            })
        );
        assert_eq!(agreement("1 / 490 (10.00%)", "2 / 490 (10.00%)"), None);
    }

    #[test]
    #[ignore = "needs the local Tesseract install"]
    fn real_tesseract_agrees_on_a_synthetic_strip() {
        let executable = std::env::var_os("TESSERACT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(crate::DEFAULT_TESSERACT));
        if !executable.is_file() {
            eprintln!("skipped: Tesseract is not installed");
            return;
        }
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cp-strip.png");
        let image = image::open(path).expect("fixture").to_rgb8();
        let outcome = read_image(&image, &executable).expect("read");
        assert_eq!(
            outcome.values,
            Some(CpValues {
                cp: 490,
                percent: 88.0,
                unused: 431
            })
        );
        assert!(outcome.diagnostic.contains("PASS 1"));
        assert!(outcome.diagnostic.contains("PASS 2"));
    }

    #[test]
    fn the_hud_box_is_small_and_inside_the_client() {
        let rect = hud_box(Rect::new(0, 0, 1920, 1080)).unwrap();
        assert_eq!(rect.x, 321);
        assert_eq!(rect.y, 3);
        assert_eq!(rect.width, 178);
        assert_eq!(rect.height, 35);
        assert!(rect.right() <= 1920);
        assert!(rect.bottom() <= 1080);
    }
}

//! Integer regions, in client or screen pixels.
//!
//! The game's saved UI layout and the captured frame are both described in
//! pixels; keeping one type for both avoids silent sign and rounding mistakes.

use image::RgbImage;
use std::fmt;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RegionError {
    #[error("region must be written as x,y,width,height")]
    Syntax,
    #[error("region {0} is too small; select at least 8×8 pixels")]
    TooSmall(String),
    #[error("region {0} is outside the {1}×{2} game area")]
    Outside(String, u32, u32),
    #[error("region {0} does not fit inside the {1}×{2} frame")]
    OutsideFrame(String, u32, u32),
}

/// A rectangle in pixels. `x`/`y` may be negative in screen space.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    pub fn bottom(self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }

    pub fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    pub fn is_valid(self) -> bool {
        self.width >= 8 && self.height >= 8
    }

    /// Parse the command-line form `x,y,width,height`.
    ///
    /// Negative origins are allowed: a game window can sit on a monitor left of
    /// the primary one.
    pub fn parse(raw: &str) -> Result<Self, RegionError> {
        let parts: Vec<&str> = raw
            .split([',', 'x', 'X'])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        if parts.len() != 4 {
            return Err(RegionError::Syntax);
        }
        let value = |index: usize| -> Result<i64, RegionError> {
            parts[index].parse::<i64>().map_err(|_| RegionError::Syntax)
        };
        let x = value(0)?;
        let y = value(1)?;
        let width = value(2)?;
        let height = value(3)?;
        if width < 0 || height < 0 || width > i64::from(u32::MAX) || height > i64::from(u32::MAX) {
            return Err(RegionError::Syntax);
        }
        let rect = Self::new(
            i32::try_from(x).map_err(|_| RegionError::Syntax)?,
            i32::try_from(y).map_err(|_| RegionError::Syntax)?,
            width as u32,
            height as u32,
        );
        if !rect.is_valid() {
            return Err(RegionError::TooSmall(raw.to_owned()));
        }
        Ok(rect)
    }

    /// The same rectangle with `top` pixels removed from its top.
    pub fn inset_top(self, top: u32) -> Option<Self> {
        if top >= self.height {
            return None;
        }
        Some(Self {
            y: self.y + i32::try_from(top).ok()?,
            height: self.height - top,
            ..self
        })
    }

    /// Crop this region from a frame whose origin is the client's top-left.
    pub fn crop(self, frame: &RgbImage) -> Result<RgbImage, RegionError> {
        let (width, height) = frame.dimensions();
        if self.x < 0
            || self.y < 0
            || self.right() > i64::from(width)
            || self.bottom() > i64::from(height)
        {
            return Err(RegionError::OutsideFrame(self.to_string(), width, height));
        }
        Ok(
            image::imageops::crop_imm(frame, self.x as u32, self.y as u32, self.width, self.height)
                .to_image(),
        )
    }

    pub fn clamp_to(self, width: u32, height: u32) -> Option<Self> {
        if self.x < 0
            || self.y < 0
            || self.right() > i64::from(width)
            || self.bottom() > i64::from(height)
        {
            return None;
        }
        Some(self)
    }
}

impl fmt::Display for Rect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{},{},{},{}",
            self.x, self.y, self.width, self.height
        )
    }
}

impl fmt::Debug for Rect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{self}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_documented_form() {
        assert_eq!(
            Rect::parse("10,20,350,300").unwrap(),
            Rect::new(10, 20, 350, 300)
        );
        assert_eq!(
            Rect::parse("-1920, 40, 350, 300").unwrap(),
            Rect::new(-1920, 40, 350, 300)
        );
        assert_eq!(
            Rect::parse("10x20x350x300").unwrap(),
            Rect::new(10, 20, 350, 300)
        );
    }

    #[test]
    fn rejects_incomplete_or_tiny_regions() {
        assert_eq!(Rect::parse("10,20,350").unwrap_err(), RegionError::Syntax);
        assert!(matches!(
            Rect::parse("10,20,2,300"),
            Err(RegionError::TooSmall(_))
        ));
        assert_eq!(
            Rect::parse("9999999999,0,10,10").unwrap_err(),
            RegionError::Syntax
        );
    }

    #[test]
    fn crop_uses_the_region_origin() {
        let frame = RgbImage::from_fn(20, 10, |x, y| image::Rgb([x as u8, y as u8, 0]));
        let crop = Rect::new(4, 2, 8, 6).crop(&frame).unwrap();
        assert_eq!(crop.dimensions(), (8, 6));
        assert_eq!(crop.get_pixel(0, 0), &image::Rgb([4, 2, 0]));
    }

    #[test]
    fn crop_outside_the_frame_is_an_error() {
        let frame = RgbImage::new(20, 10);
        assert!(Rect::new(16, 0, 8, 4).crop(&frame).is_err());
        assert!(Rect::new(-1, 0, 8, 4).crop(&frame).is_err());
    }

    #[test]
    fn inset_top_keeps_the_bottom() {
        assert_eq!(
            Rect::new(5, 10, 350, 300).inset_top(30),
            Some(Rect::new(5, 40, 350, 270))
        );
        assert_eq!(Rect::new(5, 10, 350, 30).inset_top(30), None);
    }
}

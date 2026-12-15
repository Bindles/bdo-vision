//! Bounded Windows.Media.Ocr second reader for unresolved loot rows.
//!
//! The PP-OCRv6 pass stays the primary reader. Only a row whose receipt was
//! legible but whose item name did not resolve is offered here, and the
//! pipeline still requires the same candidate on a second frame. This module
//! never writes evidence and never runs on the UI thread.

use crate::RowEscalator;
use image::RgbImage;
use std::sync::Once;

#[cfg(windows)]
mod imp {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Foundation::AsyncStatus;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

    static INIT: Once = Once::new();

    pub struct WindowsOcr {
        engine: Option<OcrEngine>,
        warned: bool,
        failures: u8,
    }

    impl WindowsOcr {
        pub fn new() -> Self {
            INIT.call_once(|| unsafe {
                // RPC_E_CHANGED_MODE means another library chose STA. The OCR
                // engine still works; only a hard initialization error matters.
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
            });
            let engine = match OcrEngine::TryCreateFromUserProfileLanguages() {
                Ok(engine) => Some(engine),
                Err(error) => {
                    eprintln!(
                        "loot reader: Windows OCR tier 2 unavailable ({error}); unresolved rows stay unknown"
                    );
                    None
                }
            };
            Self {
                engine,
                warned: false,
                failures: 0,
            }
        }

        /// Windows OCR needs a useful character height. The 480×48 model row is
        /// doubled once, then held to the engine's own maximum. The allocation
        /// is a single row, never a full feed frame.
        fn bitmap(row: &RgbImage) -> Option<SoftwareBitmap> {
            let (width, height) = row.dimensions();
            if width == 0 || height == 0 {
                return None;
            }
            let limit = OcrEngine::MaxImageDimension().unwrap_or(4_096);
            let scale = if height < 40 { 2 } else { 1 };
            let scaled_width = width.saturating_mul(scale);
            let scaled_height = height.saturating_mul(scale);
            if scaled_width > limit || scaled_height > limit {
                return None;
            }
            let mut bgra = vec![0u8; scaled_width as usize * scaled_height as usize * 4];
            for y in 0..scaled_height as usize {
                let source_y = y / scale as usize;
                for x in 0..scaled_width as usize {
                    let source_x = x / scale as usize;
                    let source = row.get_pixel(source_x as u32, source_y as u32);
                    let target = (y * scaled_width as usize + x) * 4;
                    bgra[target] = source[2];
                    bgra[target + 1] = source[1];
                    bgra[target + 2] = source[0];
                    bgra[target + 3] = 255;
                }
            }
            let writer = DataWriter::new().ok()?;
            writer.WriteBytes(&bgra).ok()?;
            let buffer = writer.DetachBuffer().ok()?;
            SoftwareBitmap::CreateCopyFromBuffer(
                &buffer,
                BitmapPixelFormat::Bgra8,
                scaled_width as i32,
                scaled_height as i32,
            )
            .ok()
        }
    }

    impl Default for WindowsOcr {
        fn default() -> Self {
            Self::new()
        }
    }

    impl RowEscalator for WindowsOcr {
        fn read_row(&mut self, row: &RgbImage) -> Option<String> {
            let engine = self.engine.as_ref()?;
            let bitmap = Self::bitmap(row)?;
            let text = engine
                .RecognizeAsync(&bitmap)
                .ok()
                .and_then(|operation| {
                    // Bound one row to a short deadline. A stuck WinRT call is
                    // cancelled and the row stays unknown, never queued behind
                    // an unbounded scan.
                    let deadline = Instant::now() + Duration::from_millis(300);
                    loop {
                        match operation.Status() {
                            Ok(AsyncStatus::Completed) => break Some(operation.GetResults()),
                            Ok(AsyncStatus::Started) if Instant::now() < deadline => {
                                std::thread::sleep(Duration::from_millis(2));
                            }
                            _ => {
                                let _ = operation.Cancel();
                                break None;
                            }
                        }
                    }
                })
                .and_then(|result| result.ok())
                .and_then(|result| result.Text().ok())
                .map(|text| text.to_string_lossy());
            if text.is_none() && self.failures < 3 {
                self.failures += 1;
                eprintln!(
                    "loot reader: Windows OCR could not read an unresolved row; it stays unknown"
                );
            }
            if !self.warned {
                self.warned = true;
                eprintln!("loot reader: Windows OCR tier 2 is active (bounded, two-frame hold)");
            }
            text
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub struct WindowsOcr;

    impl WindowsOcr {
        pub fn new() -> Self {
            Self
        }
    }

    impl Default for WindowsOcr {
        fn default() -> Self {
            Self::new()
        }
    }

    impl RowEscalator for WindowsOcr {
        fn read_row(&mut self, _: &RgbImage) -> Option<String> {
            None
        }
    }
}

pub use imp::WindowsOcr;

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a Windows OCR language pack and the PP-OCRv6 fixture"]
    fn the_windows_second_reader_returns_text_for_a_real_row() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../spike/models/fixture-tight.png");
        let row = image::open(&path)
            .unwrap_or_else(|error| panic!("open {}: {error}", path.display()))
            .to_rgb8();
        let mut reader = WindowsOcr::new();
        let text = reader
            .read_row(&row)
            .expect("Windows OCR returned no text; install an OCR language pack");
        assert!(!text.trim().is_empty());
    }
}

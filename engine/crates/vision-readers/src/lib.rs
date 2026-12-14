//! Explicit, one-shot OCR for the compatibility bridge.
//!
//! These readers are deliberately narrow: a CP snapshot may only read the
//! default HUD strip, and equipment OCR only accepts a user-supplied cropped
//! image or the bounded tooltip sweep. A failed or ambiguous read returns no
//! value; callers must publish [`Unavailable`]/`rejected`, never a zero.
//!
//! Tesseract is an existing optional desktop dependency, like the Python
//! reader. Every child process runs below normal priority, with one OpenMP
//! thread, a short deadline and a bounded input.

mod parallel;

pub mod cp;
pub mod gear;
pub mod sweep;
pub mod tesseract;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("no agreed reading: {0}")]
    NoAgreement(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Image(#[from] image::ImageError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl Error {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::Unavailable(message.into())
    }
}

/// The documented default. A missing path is reported as unavailable instead
/// of letting Tesseract look up an arbitrary executable on `PATH`.
pub const DEFAULT_TESSERACT: &str = r"C:\Program Files\Tesseract-OCR\tesseract.exe";

pub fn default_tesseract(profile: Option<&std::path::Path>) -> std::path::PathBuf {
    if let Some(profile) = profile {
        let settings = profile.join("settings.json");
        if let Ok(text) = std::fs::read_to_string(settings)
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(path) = value.get("tesseract").and_then(serde_json::Value::as_str)
            && !path.trim().is_empty()
        {
            return path.trim().into();
        }
    }
    std::path::PathBuf::from(DEFAULT_TESSERACT)
}

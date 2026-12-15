//! P3 domain parity with the shipped Python planner.
//!
//! Every module is a pure function over SQLite and bundled immutable assets,
//! except for the explicit file writes in [`craft`], [`gear`] and
//! [`native_state`]. There is no
//! network access and no OCR: cached quotes and local catalogs are the only
//! inputs. A value that cannot be established locally returns [`Error::Unavailable`]
//! instead of a zero, a guess or an invented price.
//!
//! Python remains the production owner until P6. These functions exist so the
//! bridge can serve the contracts it can reproduce exactly, while readers that
//! still need Python answer `501`.

pub mod activity;
pub mod assets;
pub mod big_drops;
pub mod browser_state;
pub mod cp;
pub mod craft;
pub mod fairy;
pub mod gear;
pub mod home;
pub mod imperial;
pub mod loot;
pub mod market;
pub mod native_state;
pub mod price_book;
pub mod profile;
pub mod workerman;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("unavailable: {0}")]
    Unavailable(String),
}

impl Error {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::Unavailable(message.into())
    }
}

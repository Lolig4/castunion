//! Mirroring errors.

use thiserror::Error;

/// Why a mirroring session could not be set up.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CastError {
    /// A JSON payload could not be parsed.
    #[error("invalid offer: {0}")]
    Json(String),

    /// The offer could not be negotiated.
    #[error("mirror negotiation error: {0}")]
    Mirror(&'static str),

    /// A socket could not be opened.
    #[error("mirroring socket error: {0}")]
    Io(#[from] std::io::Error),
}

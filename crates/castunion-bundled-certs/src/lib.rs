//! An optional `certs.json`, embedded at build time (see `build.rs`).
//!
//! Returns `None` on a normal build; `Some(bytes)` only when `CASTUNION_CERTS_FILE` named a
//! file at compile time. Consumers (the receiver platform) write these bytes to the data dir
//! when no operator-provided manifest is present, so a release artifact works out of the box
//! while an operator can still override it with their own `certs.json`.

#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/bundled.rs"));

/// The build-time-embedded manifest, or `None` if the build embedded none.
#[must_use]
pub fn bundled() -> Option<&'static [u8]> {
    BUNDLED
}

/// Whether a manifest was embedded at build time.
#[must_use]
pub fn is_present() -> bool {
    BUNDLED.is_some()
}

//! A clean entry point for the mechanism this crate vendors into `castunion`:
//! "is a usable Cast device-auth identity available in this build, and if so,
//! a provider for it."
//!
//! Mirrors how castaway's `proto-cast/src/replay.rs::ReplayIdentity` builds one
//! from a [`ReplayProvider`] — but that type also pairs the provider with a TLS
//! acceptor via `proto-cast`/`rustls`, which is not vendored here (`castunion`
//! has its own TLS stack in `castunion-cast`/`castunion-security`). This stops one
//! level short of that: a caller wires the resolved provider's credential into
//! its own TLS config and `AuthResponse`, the way `ReplayIdentity::for_connection`
//! does. See `docs/CAST-AUTH.md`.

use std::sync::Arc;

use crate::provider::{ReplayConfig, ReplayProvider};
use crate::ReplayError;

/// Whether this build carries any usable Cast replay identity: either of the two
/// bundled offline tables (CKS or AirServer), or credentials for the live CKS
/// backend.
///
/// `false` on a plain `castunion` build: this project bundles no credential
/// material (see `docs/CAST-AUTH.md`), so this only becomes `true` when an
/// operator supplies carve material themselves, the same way castaway's own
/// Nix build does.
#[must_use]
pub fn has_usable_identity() -> bool {
    crate::has_bundled_cks()
        || crate::has_bundled_identity()
        || crate::api::CksCredentials::provisioned().is_some()
}

/// Resolve a [`ReplayProvider`] for device-auth, if this build has a usable
/// identity at all.
///
/// Returns `Ok(None)` rather than an error when nothing is available — that is
/// the expected, unremarkable state for a `castunion` build with no carve, not
/// a failure a caller needs to log.
///
/// # Errors
/// Propagates [`ReplayError`] if resolution was attempted (i.e.
/// [`has_usable_identity`] said yes) but still failed.
pub async fn resolve_provider(
    config: ReplayConfig,
) -> Result<Option<Arc<ReplayProvider>>, ReplayError> {
    if !has_usable_identity() {
        return Ok(None);
    }
    let provider = ReplayProvider::resolve(config).await?;
    Ok(Some(Arc::new(provider)))
}

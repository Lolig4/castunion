//! Emit a castunion `certs.json` from cast-replay's carved CKS table.
//!
//! castunion dev tool. `castunion-security`'s `CertificateStore` loads a manifest of
//! peer certificates with precomputed device-auth signatures; `cast-replay` carries
//! exactly that, as an offline table, when it is built with a carve
//! (`CASTAWAY_AIRRECEIVER_CARVE`, see `docs/CAST-AUTH.md`). This bridges the two: one
//! `certs` entry per window the table covers — 900 two-day windows,
//! 2026-01-01 .. 2030-12-06 — so the receiver rotates across the table's whole life
//! with no live backend (which, for CKS, is the revoked source anyway).
//!
//! The emitted file is a borrowed Cast device credential (AirReceiver's, via the
//! replay mechanism). Treat it exactly like a harvested `certs.json`: **never commit
//! it**, it is not ours to redistribute. Usage:
//!
//! ```sh
//! CASTAWAY_AIRRECEIVER_CARVE=<carve dir> cargo run -p cast-certs-from-carve > certs.json
//! ```

use anyhow::{bail, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use cast_replay::{CksTable, HashAlgo};
use serde_json::json;

/// DER bytes to a PEM block with 64-column base64 body.
fn pem(der: &[u8], label: &str) -> String {
    let b64 = BASE64_STANDARD.encode(der);
    let mut body = String::new();
    for chunk in b64.as_bytes().chunks(64) {
        body.push_str(std::str::from_utf8(chunk).expect("base64 is ascii"));
        body.push('\n');
    }
    format!("-----BEGIN {label}-----\n{body}-----END {label}-----\n")
}

fn main() -> Result<()> {
    if !cast_replay::has_bundled_cks() {
        bail!(
            "this build carries no carved CKS identity. Rebuild with \
             CASTAWAY_AIRRECEIVER_CARVE pointing at a carve output directory \
             (see docs/CAST-AUTH.md)."
        );
    }
    let table = CksTable::load().context("loading the carved CKS table")?;

    // The Google device certificate and its intermediate are shared by every
    // window; read them off window 0.
    let w0 = table.window(0).context("table has no window 0")?;
    let anchor = table
        .credential_at(w0.start_unix())
        .context("building the window-0 credential")?;
    let cpu = pem(anchor.device_cert_der(), "CERTIFICATE");
    let mut ica = String::new();
    for der in anchor.intermediates_der() {
        ica.push_str(&pem(der, "CERTIFICATE"));
    }

    // One manifest entry per window: its own reissued peer certificate (validity =
    // that window, so a sender accepts exactly the current one) and that window's
    // precomputed SHA-1/SHA-256 signatures. The peer key is constant across windows.
    let mut certs = Vec::new();
    let mut index = 0u32;
    while let Some(window) = table.window(index) {
        let cred = table
            .credential_at(window.start_unix())
            .with_context(|| format!("building the credential for window {index}"))?;
        let (peer_cert_der, peer_key_pkcs8_der) = cred.tls_identity();
        certs.push(json!({
            "pu": pem(peer_cert_der, "CERTIFICATE"),
            "pr": pem(peer_key_pkcs8_der, "PRIVATE KEY"),
            "sig_sha1": BASE64_STANDARD.encode(cred.signature(HashAlgo::Sha1)),
            "sig_sha256": BASE64_STANDARD.encode(cred.signature(HashAlgo::Sha256)),
        }));
        index += 1;
    }

    let manifest = json!({ "cpu": cpu, "ica": ica, "certs": certs });
    println!("{}", serde_json::to_string_pretty(&manifest)?);
    eprintln!("emitted {index} windows through the table horizon");
    Ok(())
}

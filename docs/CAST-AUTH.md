# Cast device-auth: the vendored replay mechanism

`castunion` vendors castaway's Google Cast device-auth **replay mechanism**
(crates `cast-replay`, `crypto-cast-auth`, `castaway-paths`, `cast-registry`,
all MIT, Copyright 2026 Chaz Schlarp — see `NOTICE`). It does **not** vendor
any credential material. There is no Nix carve in this project and there is
no plan to add one.

## Why this exists at all

A Cast sender's `AuthChallenge` wants a Google-issued device certificate chain
plus a signature over the receiver's own TLS certificate. No software receiver
holds a Google device private key — those are provisioned into hardware. Every
free receiver that authenticates to stock sender apps does it by **replaying**
a signature someone else's licensed product (AirReceiver/AirServer) made once,
because Openscreen's sender lets the receiver echo an *empty* nonce: the
signed blob then covers the peer certificate alone, so one precomputed
signature stays valid for that certificate's whole life. `cast-replay` is that
mechanism, carrying two independent precomputed-signature tables (`cks` from
AirReceiver, `airserver` from AirServer) plus the live backends that refresh
them.

## What is and isn't here

- **Mechanism: ported.** The window math, the CKS/AirServer wire clients, the
  CRL check, the peer-certificate re-issue, the disk cache, the fallback
  order — all vendored, unmodified apart from the Cargo/workspace plumbing.
- **Identity: absent.** `cast-replay`'s `build.rs` embeds the two offline
  tables (and the AirServer KEK, and the live CKS credentials) only when a set
  of `CASTAWAY_*` environment variables point at carved files. On a plain
  `cargo build`, with none of those set, `build.rs` emits `None` for every one
  of them — this is castaway's own documented fallback, not something this
  vendoring had to add. `cast_replay::has_bundled_cks()`,
  `cast_replay::has_bundled_identity()` (AirServer), and
  `cast_replay::availability::has_usable_identity()` all return `false` here.
- **Entry point.** `cast_replay::availability::{has_usable_identity,
  resolve_provider}` is the clean seam: `has_usable_identity()` is a cheap
  check a caller can use to skip the whole path, and `resolve_provider` builds
  a `cast_replay::ReplayProvider` (the same type castaway's
  `proto-cast/src/replay.rs::ReplayIdentity` wraps) when one is available, or
  `Ok(None)` otherwise. It stops one level short of `ReplayIdentity`: it does
  not pair the credential with a `rustls::ServerConfig`/`DeviceAuthResponder`,
  because that pairing lives in castaway's `proto-cast`, which is not vendored
  here — `castunion` has its own TLS stack (`vibecast-cast`/
  `vibecast-security`). Wiring `resolve_provider`'s output into that stack,
  behind the `vibecast-security` auth-provider trait the architecture doc
  describes, is future work and is **not** done by this change.

## Consequence for an operator

Out of the box, `castunion` casts to any sender that skips device-auth (VLC,
pychromecast, …). Getting stock Google/YouTube apps to cast against it still
needs a real credential, and there are exactly two ways to get one, same as
before this vendoring:

1. **`certs.json`** — the existing vibecast path. Harvest a manifest from a
   real device or AirReceiver/AirServer install and place it at
   `{data_dir}/certs.json` as already documented.
2. **Carve** — the castaway path. Run AirReceiver's/AirServer's installer
   through the carve tooling castaway ships (not part of this repo) to
   produce the files `cast-replay/build.rs` reads from
   `CASTAWAY_AIRSERVER_CARVE`/`CASTAWAY_AIRRECEIVER_CARVE` (plus the KEK/CKS
   env vars), then build with those variables set.

Neither path's credential material is ever committed here. The files under
`crates/cast-replay/fixtures/` are not that material: `pinned_roots.pem` and
`roots/*.der` are the public Cast trust anchors (verbatim from Chromium/
openscreen), `cast-crl-latest.bin` is the public Cast device CRL, and the two
AirServer `.sqlite` test databases are re-keyed under a test-only KEK (see
`fixtures/airserver/README.md`) — none of these is a usable device credential.
No device certificate, private key, peer key or precomputed signature is
checked in anywhere in this tree; those only exist in `OUT_DIR` when a carve's
environment variables are set at build time.

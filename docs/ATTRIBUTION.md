# CastUnion — Attribution

CastUnion is a standalone project (not a fork of any single upstream) that brings
together code and design from six upstream projects to build one universal
Cast/mirroring receiver: an Android app (phone, tablet, TV, Fire TV) plus Windows,
Linux and macOS builds.

This document maps each CastUnion component to the upstream project it derives
from. The legally binding notices and the full license texts are in
[`NOTICE`](../NOTICE) at the repository root.

## Component → upstream mapping

| CastUnion component | Derives from | Author | Upstream license |
| --- | --- | --- | --- |
| Backbone: Rust CastV2 core (`castunion-proto`, `castunion-cast`, `castunion-messages`, `castunion-security`, `castunion-discovery`), player bridge (`castunion-bridge`, `castunion-player-api`), runtime (`castunion-core`, `castunion-receiver`, `castunion-platform`), apps/SDK (`castunion-sdk`, `castunion-apps-*`), settings (`castunion-settings`), CLI desktop server (`castunion-cli`), UniFFI facades (`castunion-ffi`, `castunion-primitives-ffi`) | **vibecast** | Nils Emil Svensson | MIT |
| Google Cast device authentication: `cast-replay` (credential resolution, cache, rotation), `crypto-cast-auth` (device-auth signing), `castaway-paths`, `cast-registry` | **castaway** | Chaz Schlarp | MIT |
| Screen mirroring: `castunion-apps-mirroring` (`offer`, `rtp`, `rtcp`, `receiver`, `stream`), subtype patch for the vendored `mdns-sd` (`vendor/`) | **castaway** (`proto-cast`) | Chaz Schlarp | MIT |
| UI: dashboard, player OSD (Android frontend) | **LeanCast** | addozhang | Apache-2.0 |
| UI: theme ("wine" palette), now-playing screen (Android frontend) | **Hearth** | 2archiver | Apache-2.0 |
| UI: QR-code connect screen concept | **FCast** | FUTO | MIT |
| UI and receiver design inherited through Hearth (Hearth is a fork of PhairPlay); AirPlay/DLNA reference | **PhairPlay** | mazer666 / PhairPlay Contributors | Apache-2.0 |
| DLNA/UPnP reception (planned) | **castaway** (`proto-dlna`) / **LeanCast** | Chaz Schlarp / addozhang | MIT / Apache-2.0 |
| AirPlay reception: `castunion-airplay` (`pairing`, `fairplay`, `mirror`, `audio`, `control`) | **castaway** (`proto-airplay`, `crypto-fairplay`) | Chaz Schlarp | MIT |
| FairPlay key derivation: `castunion-playfair` | **castaway** (`crypto-playfair`), a transcription of `playfair` from **UxPlay** / RPiPlay | Chaz Schlarp / the playfair authors | **GPL-3.0** |

The same mapping, in the wording of the architecture document, is in
[`CASTUNION-ARCHITECTURE.md`](CASTUNION-ARCHITECTURE.md) ("Herkunft der Teile").

## License compatibility

All six upstreams are permissively licensed: **vibecast**, **castaway** and
**FCast** under the MIT License, and **LeanCast**, **Hearth** and **PhairPlay**
under the Apache License 2.0. MIT and Apache-2.0 are both OSI-approved,
GPL-compatible permissive licenses that impose only notice-retention and
attribution obligations — there is no copyleft conflict between them, and both
allow combining the code into a single distributed work as well as relicensing
the combined work. CastUnion itself is distributed under the MIT License (see
[`LICENSE`](../LICENSE)); the upstream notices and license texts are retained in
full in [`NOTICE`](../NOTICE). Hearth is a fork of PhairPlay, so the PhairPlay
attribution applies both directly and via Hearth.

**Exception — AirPlay mirroring.** `castunion-playfair` is GPL-3.0. A build that
contains it (the default, cargo feature `fairplay`) may only be distributed as a
whole under the GPL-3.0. Building with `--no-default-features` leaves it out; what
remains is MIT/Apache-2.0 and still plays unencrypted AirPlay audio, but iPhones,
iPads and Macs cannot connect to it.

## Notes on the upstream licenses

- **vibecast** — `LICENSE`: MIT, `Copyright (c) 2026 Nils Emil Svensson`.
- **castaway** — `LICENSE`: MIT, `Copyright (c) 2026 Chaz Schlarp`.
- **LeanCast** — `LICENSE`: Apache License 2.0, shipped unmodified, i.e. with the
  appendix placeholder `Copyright [yyyy] [name of copyright owner]` left
  unfilled. No copyright year or holder is asserted by the upstream license file;
  copyright belongs to the LeanCast authors (maintainer: addozhang).
- **Hearth** — `LICENSE`: Apache License 2.0, `Copyright 2026 PhairPlay
  Contributors` (inherited from its PhairPlay fork lineage).
- **FCast** — `LICENSE`: MIT, `Copyright (c) 2023 FUTO`.
- **PhairPlay** — `LICENSE`: Apache License 2.0, `Copyright 2026 PhairPlay
  Contributors`.
- None of the six upstream repositories ships a `NOTICE` file, so no upstream
  NOTICE text is reproduced; the required attribution statements are in
  [`NOTICE`](../NOTICE), which also contains the full Apache License 2.0 text.

# service.castunion (CastUnion for Kodi)

Kodi service add-on that bridges Kodi playback to a castunion receiver.

It connects to castunion's player WebSocket endpoint (`/player`), **registers**
its identity and capabilities (name, platform, codecs, resolution, DRM), then
executes playback commands and reports Kodi playback state back to castunion.
castunion gives this player its own Cast device named `<player name> [CastUnion]`
(the `[CastUnion]` suffix is added by the server; the base name defaults to
`Kodi` and is configurable under the add-on's **Player** settings, along with
resolution, codecs, HDR, Widevine level, and HDMI HDCP level — all
selectable, with sensible auto-detected defaults).

The **HDMI HDCP level** cannot be auto-detected (Kodi cannot read the
negotiated link), so `auto` assumes 2.2 on Android. If Prime Video fails
to start playback on an older TV — typically a 1080p panel with an HDCP
1.4 link — set it to `1.4`: Prime embeds the claimed level in its
Widevine keys, and UHD keys (HDCP 2.2 policy) are unusable on such a
link. Prime never serves UHD to a 1.4 link regardless.
Server-provided app settings are available through **Player** -> **App settings...**.
They remain server-authoritative and become read-only while disconnected.

## Requirements

- Kodi `21.3+`
- castunion running with player server enabled (default port `8010`)
- Dependencies from Kodi repo:
  - `script.module.inputstreamhelper`
  - `script.module.websocket`

## Install

1. Zip the add-on directory:

   ```bash
   cd kodi
   zip -r service.castunion.zip service.castunion
   ```

2. In Kodi: `Add-ons` -> `Install from zip file` -> select
   `service.castunion.zip`.

3. Configure add-on settings:
   - `castunion host`: host where castunion player server is reachable
   - `castunion port`: usually `8010`

## castunion side

Start the castunion receiver so Kodi can reach the player server endpoint. The
player bridge is on by default at `:8010` — no separate flag is needed:

```bash
cargo run -p castunion-cli -- --name "Living Room"
```

or, after `cargo build -p castunion-cli --release`:

```bash
./target/release/castunion --name "Living Room"
```

If you run castunion and Kodi on different machines, ensure firewall/network rules
allow Kodi to reach `http://<castunion-host>:8010` and
`ws://<castunion-host>:8010/player`.

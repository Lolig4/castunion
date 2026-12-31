# CastUnion

A free, open-source universal Cast receiver — one app for Android (phone,
tablet, TV, Fire TV), Windows, and Linux.

> Work in progress. The Cast core and builds are inherited from
> [vibecast](https://github.com/emilsvennesson/vibecast); the device-auth port
> and the new UI are being brought in from the upstream projects listed below.

## What it is

CastUnion is a **standalone project, not a fork**. It combines the parts that
already work well in the wider casting ecosystem into a single receiver:

- **Cast core, multi-platform builds, discovery, player bridge** —
  [vibecast](https://github.com/emilsvennesson/vibecast): a native CastV2
  receiver in Rust that advertises itself over mDNS and serves an embedded
  Shaka Player bridge, with Linux/macOS/Android artifacts already building.
- **Google Cast device authentication** —
  [castaway](https://github.com/schlarpc/castaway) (`cast-replay` +
  `crypto-cast-auth`): the signature-replay mechanism, two identities, CRL and
  rotation.
- **UI** — dashboard and player OSD from
  [LeanCast](https://github.com/addozhang/leancast), theme and now-playing from
  [Hearth](https://github.com/2archiver/Hearth), and the QR connect screen from
  [FCast](https://github.com/futo-org/fcast).
- **AirPlay** — screen mirroring plus audio/music with cover art, from
  [PhairPlay](https://github.com/mazer666/PhairPlay) (the FairPlay part is
  GPL-3.0; see the License section).
- **Screen mirroring** — the Android "Cast screen" tile and Chrome tab/desktop
  casting, decoded on-device.

The bundled apps (YouTube, Prime Video, SVT Play, TV4 Play, Viaplay, DAZN) and
the Kodi add-on come along with the vibecast backbone.

- Plan, component→source mapping and frozen interfaces:
  [`docs/CASTUNION-ARCHITECTURE.md`](docs/CASTUNION-ARCHITECTURE.md)
- Which part came from which upstream: [`docs/ATTRIBUTION.md`](docs/ATTRIBUTION.md)

## Platforms

| Platform | Status |
|---|---|
| **Android** (phone, tablet, TV, Fire TV) | APK; receiver runs as a foreground service, UI via the UniFFI facade |
| **Linux** (x86_64, aarch64) | `castunion` desktop binary (release tarballs) |
| **Windows** | installer (`castunion-install-windows-x86_64.exe`) + zip |
| **macOS** (Apple Silicon) | `.pkg` + tarball |

## Install

Take a package from the **[newest release](https://github.com/Lolig4/castunion/releases/latest)**,
or install for your user without root/admin:

```bash
# Linux (x86_64/aarch64) and macOS (Apple Silicon) — into ~/.local/bin
curl -fsSL https://raw.githubusercontent.com/Lolig4/castunion/main/install.sh | sh
```

```powershell
# Windows 10/11 — into %LOCALAPPDATA%\castunion
irm https://raw.githubusercontent.com/Lolig4/castunion/main/install.ps1 | iex
```

| | Install | Remove |
|---|---|---|
| **Fedora** | `sudo dnf install https://github.com/Lolig4/castunion/releases/latest/download/castunion-linux-x86_64.rpm` | `sudo dnf remove castunion` |
| **Debian, Ubuntu** | `curl -LO https://github.com/Lolig4/castunion/releases/latest/download/castunion-linux-x86_64.deb && sudo apt install ./castunion-linux-x86_64.deb` | `sudo apt remove castunion` |
| **Arch, CachyOS** | `curl -LO https://github.com/Lolig4/castunion/releases/latest/download/castunion-linux-x86_64.pkg.tar.zst && sudo pacman -U castunion-linux-x86_64.pkg.tar.zst` | `sudo pacman -R castunion` |
| **Windows** | the installer `.exe` above (double-click), or the PowerShell line | Installed apps, or `castunion-uninstall` |
| **macOS** | `castunion-macos-aarch64.pkg` (double-click) | delete `/usr/local/bin/castunion` |
| **Android** | `castunion-android.apk` (sideload) | uninstall the app |

The default build includes AirPlay (GPL-3.0); see the License section.

## The Google Cast authentication reality

Please read this before filing a bug. Google Cast senders verify a
**Google-issued device certificate chain**, and nobody outside Google hardware
holds the matching private key. Every free receiver therefore *replays*
signatures captured from other products. Consequently:

- **Out of the box** only clients that skip the auth step can cast — VLC,
  `pychromecast`, and similar. CastUnion is a fully working receiver for those.
- **Stock phone apps (YouTube, Google Home) and Chrome require credentials.**
  Official release artifacts (the APK, the packages, the installers) bake in a
  `certs.json` manifest, so they cast to those apps out of the box. To build it
  yourself, or to override the bundled one, supply device-auth material either
  1. as a `certs.json` manifest harvested from a real device / AirReceiver,
     placed in the app data directory (the vibecast path; an existing file wins
     over the bundled one), or
  2. produced by castaway's carve tooling from pinned installers
     (the cast-auth path).
- The repository holds only an AES-encrypted blob (`packaging/certs.json.gz.enc`),
  never plaintext; the build decrypts it with the `CERTS_JSON_PASSPHRASE` CI
  secret. No replayed identity is guaranteed to keep working: Google can revoke
  one at any time.

Nothing here bypasses Google's check — the credentials do the work, and you
supply them.

## Build

### Desktop (Linux, macOS)

```sh
# Run the server directly. Binary name: `castunion`
cargo run -p castunion-cli

# Release build
cargo build -p castunion-cli --release
```

Start it, then connect the browser player (`http://<host>:8010/`) or the Kodi
add-on. Each connected player is advertised as its own Cast device. Flags
override `{data_dir}/config.toml`: `--certs`, `--data-dir`, `--model`,
`--bind-host`, `--player-port`, `--log-level`.

### Android

Cross-compiles the UniFFI facade per ABI, generates the Kotlin bindings, and
builds the APK. Needs **JDK 17**, **Android NDK r28+**, and **`cargo-ndk`**
(`cargo install cargo-ndk`).

```sh
# .so per ABI
cargo ndk -t arm64-v8a -t x86_64 -P 24 build --release -p castunion-ffi

# app + lint gate
cd android && ./gradlew :app:assembleDebug lintDebug ktlintCheck detekt
```

See [`android/README.md`](android/README.md) for certificate provisioning and
on-device validation over adb.

### Tests and lint

```sh
cargo nextest run --all-features --profile ci
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
```

## Credits

CastUnion exists because of six upstream projects, all permissively licensed
(MIT / Apache-2.0). Copyright lines, source URLs and license texts are in
[`NOTICE`](NOTICE):

- [vibecast](https://github.com/emilsvennesson/vibecast) — Nils Emil Svensson (MIT)
- [castaway](https://github.com/schlarpc/castaway) — Chaz Schlarp (MIT)
- [LeanCast](https://github.com/addozhang/leancast) — addozhang (Apache-2.0)
- [Hearth](https://github.com/2archiver/Hearth) — 2archiver (Apache-2.0)
- [FCast](https://github.com/futo-org/fcast) — FUTO (MIT)
- [PhairPlay](https://github.com/mazer666/PhairPlay) — mazer666 (Apache-2.0)

## License

CastUnion is released under the MIT license; the combined work is an
MIT/Apache-2.0 aggregate because parts of the UI derive from Apache-2.0
projects. See [`LICENSE`](LICENSE) for our own terms and [`NOTICE`](NOTICE) for
the upstream copyright lines and license texts that must be preserved.

One part is different: AirPlay mirroring uses `castunion-playfair`, which is GPL-3.0.
A build with it (the default) may only be passed on under the GPL-3.0; build with
`--no-default-features` to leave it out. See [`docs/ATTRIBUTION.md`](docs/ATTRIBUTION.md).

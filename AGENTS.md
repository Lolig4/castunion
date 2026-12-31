# AGENTS.md

Canonical agent & developer guide for castunion. `CLAUDE.md` imports this file via
`@AGENTS.md` so Claude Code and other coding agents (Codex, Cursor, Aider, etc.)
read the same single source.

## Behavioral guidelines

These bias toward caution over speed. For trivial tasks, use judgment.

### Think before coding

Don't assume. Don't hide confusion. Surface tradeoffs.

- State assumptions explicitly. If uncertain, ask.
- If multiple interpretations exist, present them — don't pick silently.
- If a simpler approach exists, say so. Push back when warranted.
- If something is unclear, stop. Name what's confusing. Ask.

### Simplicity first

Minimum code that solves the problem. Nothing speculative.

- No features beyond what was asked.
- No abstractions for single-use code.
- No "flexibility" or "configurability" that wasn't requested.
- No error handling for impossible scenarios.
- If you write 200 lines and it could be 50, rewrite it.

### Surgical changes

Touch only what you must. Clean up only your own mess.

- Don't "improve" adjacent code, comments, or formatting.
- Don't refactor things that aren't broken.
- Match existing style, even if you'd do it differently.
- If you notice unrelated dead code, mention it — don't delete it.
- Remove imports/variables/functions that YOUR changes made unused.

Every changed line should trace directly to the request.

### Goal-driven execution

Define success criteria. Loop until verified.

- "Add validation" → write tests for invalid inputs, then make them pass.
- "Fix the bug" → write a test that reproduces it, then make it pass.
- "Refactor X" → ensure tests pass before and after.

For multi-step tasks, state a brief plan with a verification check per step.

## Tool usage

Always use Context7 when you need code generation, setup/configuration steps, or
library/API documentation — even for well-known libraries. Resolve the library ID
first, then query its docs. Use web search for up-to-date docs when Context7
lacks coverage. The `.mcp.json` config provisions Context7.

Do not use Context7 for: refactoring, writing scripts from scratch, debugging
business logic, code review, or general programming concepts.

## Project overview

castunion is a **native Google Cast receiver** written in Rust. It impersonates a
Chromecast: it speaks the CastV2 TLS protocol (device auth, heartbeat, receiver
namespace), advertises itself over mDNS + the eureka `/setup/eureka_info` HTTP
endpoint, and routes `LAUNCH`/`LOAD` to bundled app providers. A player bridge
serves an embedded Shaka Player page over HTTP/WebSocket and proxies DRM license
+ DASH/HLS manifest requests (with normalization).

**Per-player receivers.** castunion is not one advertised device: each *player*
(the browser Shaka page, the Kodi add-on, a native player) connects to the
shared player bridge's `/player` WebSocket and **registers** its identity + a
`PlayerCapabilities` (platform, DRM systems + security level, codecs, max
resolution, HDR, HDCP). The orchestrator (`castunion-platform::manager`) then
spins up a *dedicated* Cast receiver for that player — its own friendly name
(`<reported name> [CastUnion]`), stable installation-scoped device id, and
dynamically-assigned CastV2/eureka ports — so senders see one distinct Chromecast per player,
advertising that player's real capabilities. The receiver is torn down when the
player disconnects (ephemeral). All per-player receivers share one harvested
device certificate (varying only the identity strings). A player's capabilities
reach app sessions via `ctx.receiver.capabilities`, so apps make conditional
decisions per selected player (e.g. Prime Video derives its whole device profile
from them).

Apps declare typed runtime settings in their `AppManifest`. The shared
`castunion-settings` service persists overrides in `{data_dir}/settings.json` and
gives each player an isolated app-settings view. The bridge synchronizes that
view with generic player UIs; app sessions read live values through
`ctx.settings`. Do not reintroduce raw per-app JSON configuration or
app-specific settings branches outside the owning app crate.

The compose/orchestration logic — assemble certs + shared bridge + the
per-player orchestrator, then start/observe/stop — lives in `castunion-platform`,
shared by two platform bindings: `castunion-cli` (binary name `castunion`; the
desktop Linux/macOS server, mDNS discovery, TOML config, Ctrl-C lifecycle) and
`castunion-ffi` (a `cdylib` + UniFFI facade generating Kotlin/Swift/… bindings
for native Android/iOS frontends; per-player discovery is delegated to the
frontend via `PlayerObserver`, e.g. Android `NsdManager`). See `android/` for
the Android TV frontend.

## Workspace layout

Cargo workspace of focused crates under `crates/`. Layering is strict:

```
castunion-proto        CastV2 protobuf + length-prefixed framing          (leaf)
castunion-security     Device-auth material + TLS cert rotation           (leaf)
castunion-cast         CastV2 TLS transport: connection actor             (proto, security)
castunion-discovery    Cast identity/TXT + eureka HTTP/HTTPS; mDNS (feat) (security)
castunion-messages     Cast JSON message models (serde)                   (leaf)
castunion-settings     Typed app schemas + persisted live settings         (leaf)
castunion-player-api   Player/proxy seams + wire protocol + manifest utils (messages, settings)
castunion-sdk          Stable app-author SDK (+ capabilities/settings)     (messages, settings)
castunion-apps-*       Bundled apps (SVT Play, TV4 Play, Viaplay, Prime, DAZN) (sdk ONLY)
castunion-bridge       Player bridge: registration + routing + proxy      (player-api, settings)
castunion-core         Receiver runtime: device hub + coordinator         (cast, messages, player-api, sdk, settings)
castunion-receiver     Generic per-receiver composition (reusable)        (cast, core, discovery, security, player-api, sdk)
castunion-platform     Compose + per-player orchestrator + Config         (receiver, bridge, core, apps, …)
castunion-cli          Desktop binding: args + Ctrl-C lifecycle           (platform)
castunion-ffi          cdylib + UniFFI facade for the receiver (Kotlin/Swift/…) (platform)
castunion-primitives-ffi  cdylib + UniFFI facade for the Cast building blocks (proto, security, discovery)
uniffi-bindgen        Version-locked uniffi-bindgen CLI (dev tool)       (uniffi[cli])
```

Two UniFFI facades sit over the workspace, each a thin, purpose-shaped view —
`castunion-ffi` exposes the *receiver* (over `castunion-platform`) for the
Android/iOS frontends; `castunion-primitives-ffi` exposes the reusable *Google
Cast building blocks* (`CertBundle`/device-auth reply, frame parse/serialize,
payload decode, `CastAdvertiser`) to foreign languages. The primitives facade
depends **only on the extractable Cast layer** (`proto`/`security`/`discovery`,
never platform/receiver/apps/bridge) so it can move with that layer if the Cast
implementation is ever split into a standalone crate. Its first consumer is the
`tools/capture/` dev tool (see below).

`castunion-core` does **not** depend on `castunion-bridge`: the `Player` command
sink and `ProxyRegistrar` proxy seams live in `castunion-player-api`, so the
generic runtime is decoupled from the concrete Shaka/Kodi bridge.
`castunion-receiver` is the app-agnostic "one Cast receiver" composition and can
be reused independently of castunion's apps/bridge/branding.

`castunion-discovery` always exposes the portable `CastAdvertisement`
identity/TXT + eureka endpoints; the `mdns-sd` responder (`MdnsResponder`) is
behind an `mdns` cargo feature that only `castunion-cli` enables, so the
`castunion-ffi` cdylib never links `mdns-sd` (it advertises via `PlayerObserver`
facts). The reported LAN IP is injected via `PlatformInputs.local_ip`
(`None` = derive from the routed interface).

**App crates depend ONLY on `castunion-sdk`.** No transport, TLS, or bridge
types leak into app code. To add an app, model it on `castunion-apps-svtplay`
(the reference app) and register it in
`crates/castunion-platform/src/lib.rs::build_app_providers` (both bindings then
pick it up automatically).

## Build, run, test

```sh
# Build / run the server (players register over the bridge; each becomes a device)
cargo run -p castunion-cli                          # binary named `castunion`
cargo run -p castunion-cli -- --model "Chromecast"  # override the reported model
cargo build -p castunion-cli --release              # release binary

# Tests
cargo nextest run --all-features --profile ci     # main suite (CI profile)
cargo test --doc --all-features                   # doctests

# Lint / format / supply chain
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo deny check                                  # advisories + licenses + bans
cargo doc --no-deps --all-features                # rustdoc build (must be warning-free)
actionlint .github/workflows/*.yml                # lint GitHub Actions (brew install actionlint)

# Install / package (same code CI runs — see docs/ci-cd.md)
cargo xtask install                               # build castunion into ~/.local/bin
cargo xtask package --local                       # this system's own .deb/.rpm/.pkg.tar.zst
cargo xtask package                               # all: distro containers + windows + android
cargo xtask package fedora                        # one kind (arch|debian|fedora|windows|macos|android)
```

CLI flags (override `config.toml`): `--certs`, `--data-dir`, `--model`,
`--bind-host`, `--player-port`, `--log-level`. Data dir defaults to
`$HOME/.castunion`; config lives at `{data_dir}/config.toml`; certs at
`{data_dir}/certs.json`. The shared player bridge defaults to `:8010`; each
per-player receiver binds **OS-assigned** CastV2/eureka ports (advertised via
mDNS), so senders find them regardless of port.

```sh
# Android (Android TV) frontend — needs cargo-ndk + NDK r28+ + JDK 17.
# Cross-compiles castunion-ffi per ABI, generates UniFFI Kotlin bindings, builds the APK.
cargo ndk -t arm64-v8a -t x86_64 -P 24 build --release -p castunion-ffi   # .so per ABI
cd android && ./gradlew :app:assembleDebug lintDebug ktlintCheck detekt   # app + lint gate
```

See `android/README.md` for cert provisioning and on-device validation over adb.

## CI/CD

One workflow, **`.github/workflows/packages.yml`** (details in `docs/ci-cd.md`),
modelled on the nominal build pipeline and driven entirely by
`cargo xtask package` — the same code a developer runs locally:

- On a **pull request** it runs `check` (fmt, clippy, test, `cargo deny`) and
  builds a debug-signed APK.
- On **`workflow_dispatch`** it builds every package and leaves them as
  artifacts.
- On a **tag `vX.Y.Z`** it builds the `.deb`/`.rpm`/Arch packages (in distro
  containers), the Windows installer, the macOS `.pkg`, and the release-signed
  APK, then publishes a GitHub release: Linux goes up first; Windows, macOS and
  the APK are added to the same release as each finishes.

Releasing is manual and tag-driven (no release-please, no container image, no
Homebrew tap): bump `[workspace.package].version` in `Cargo.toml` and
`appVersionName` in `android/app/build.gradle.kts`, add a `## X.Y.Z` section to
`CHANGELOG.md` (its body becomes the release notes), commit, then push the tag
`vX.Y.Z`. `cargo xtask check-version vX.Y.Z` enforces that the tag, `Cargo.toml`
and `CHANGELOG.md` agree. Third-party actions are SHA-pinned; don't unpin.
Dependency auto-updates (Dependabot) are **off** for now.

## Invariants

- **`#![forbid(unsafe_code)]`** in every library crate. Do not relax this. The
  sole exception is `castunion-ffi`: `uniffi::setup_scaffolding!()` emits
  `unsafe extern "C"` scaffolding, so it uses `#![deny(unsafe_code)]` instead
  (still forbids hand-written unsafe; the generated code carries its own
  `#[allow]`). No hand-written `unsafe` is permitted anywhere.
- **No secrets in logs/tracing.** Never log tokens, license challenges/responses,
  cert private keys, or device-auth signatures. Tracing fields must be non-sensitive.
- **`thiserror` per crate** for error enums. Apps may hand-roll `Display`+`Error`
  for dynamic-message errors, but prefer `thiserror` where the message is static.
- **Errors are useful and typed.** No stringly-typed errors; use the crate's error
  enum (`castunion-platform` exposes `PlatformError`; `castunion-ffi` maps it to the
  UniFFI `ReceiverError`). `anyhow` is confined to the `castunion-cli` binary.
- **Tests validate real behavior** — protocol round-trips, state transitions, error
  paths, regressions. Do not write tests that assert log output or that a specific
  private helper was called.
- **Certificate material is gitignored.** Never commit `*.pem`, `*.key`, `certs/`,
  or a *plaintext* `certs.json`. The one committed exception is
  `packaging/certs.json.gz.enc` — the bundled manifest, gzip-compressed and
  AES-256-encrypted (`openssl enc -aes-256-cbc -pbkdf2`); the passphrase lives
  only in the `CERTS_JSON_PASSPHRASE` CI secret, never in the repo. The
  `scripts/` directory (capture/credential dev tooling) is gitignored and
  untracked — keep it that way.
- **Bundled certs are opt-in at build time.** `castunion-bundled-certs` embeds a
  manifest only when `CASTUNION_CERTS_FILE` points at one; a plain `cargo build`
  embeds nothing. `cargo xtask {install,package}` decrypt
  `packaging/certs.json.gz.enc` (given `CASTUNION_CERTS_PASSPHRASE`) and set that
  env for the build, so release artifacts carry the manifest and work out of the
  box. At runtime the receiver writes the embedded manifest into the data dir
  only when no operator-provided `certs.json` exists (an existing file wins).

## Conventions

- Edition 2021, `rust-version = "1.91"` (`cargo-platform`/uniffi-bindgen floor), `max_width = 100` (rustfmt).
- Workspace deps declared once in the root `[workspace.dependencies]`; crates
  inherit via `xxx.workspace = true`. Add new deps there, not per-crate.
- `publish = false` workspace-wide (unpublished internal crates).
- `rsa` 0.10 (`deny.toml`) is used only by the vendored cast-auth replay crates
  for offline, one-shot peer-cert re-issue — never runtime signing over
  attacker-chosen input. 0.10 carries the RUSTSEC-2023-0071 (Marvin) fix, so that
  advisory is no longer ignored.
- `deny.toml` ignores three build-time-only / dev-tool-only advisories, each with
  a comment: `RUSTSEC-2024-0370` (proc-macro-error, via `xot`), `RUSTSEC-2026-0374`
  (basic-toml, via uniffi-bindgen's askama), and `RUSTSEC-2023-0037`
  (xsalsa20poly1305, only reachable through the `cast-certs-from-carve` dev tool).
  None is linked into the shipped receiver.
- Commit messages follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/):
  `<type>(<scope>): <description>` (e.g. `feat(svtplay): add app provider`,
  `fix(viaplay): slow LOAD`, `refactor(bridge)!: split routing` = breaking).
  Scope is the crate/area. Do not commit unless explicitly asked.
- PR titles mirror this format; squash-merging yields one conventional commit.

## Kodi add-on

`kodi/service.castunion/` is a Python Kodi add-on that bridges Kodi playback to
castunion's player WebSocket endpoint (`/player`). It is a **client** of the
receiver, not part of the receiver. Kodi add-ons are inherently Python, so this
directory stays Python. The Rust receiver serves the `/player` endpoint the
add-on connects to; no special flags are needed (player bridge is on by default).

On connect the add-on sends a `register` frame (`{type:"register", playerId,
name, capabilities}`) as its first message — its name defaults to `Kodi`
(configurable, plus resolution/codecs/HDR/Widevine level under the add-on's
**Player** settings; auto-detected by default) — and castunion advertises it as
`Kodi [CastUnion]`. The embedded browser player (`crates/castunion-bridge/assets/
player.js`) registers the same way.

## Capture dev tool

`tools/capture/` is a **standalone** [uv](https://docs.astral.sh/uv/)-managed
Python tool for reverse-engineering Cast apps. It is **not** part of the castunion
binary and adds no Python to the Rust build. It builds a Cast MITM proxy purely
from `castunion-primitives-ffi`'s generated Python bindings (`CertBundle`,
`try_parse_frame`/`serialize_frame`, `decode_payload_json`, `CastAdvertiser`) —
no protocol is re-implemented — and runs [mitmproxy](https://mitmproxy.org) as a
library in WireGuard mode for the receiver's decrypted HTTP/HTTPS egress. It logs
`cast.jsonl` + `http.jsonl` (merge by `ts`).

Setup + usage live in `tools/capture/README.md`. Regenerate the bindings after
changing the FFI: `tools/capture/regenerate-bindings.sh` (writes the git-ignored
`generated/`). The tool is **read-only toward the device**: the WireGuard tunnel
that routes egress to mitmproxy is enabled by the operator in the WireGuard app;
the tool never toggles it (it only prints the requirement + a status hint). The
mitmproxy CA must be trusted in the device's **system** store, and the tunnel's
`AllowedIPs` must exclude the LAN so CastV2 + mDNS stay local.

## Known limitations

- `castunion-bridge` uses `std::sync::Mutex::lock().unwrap()` in production paths
  (poison = panic). Deliberate for a server; revisit only if poison-panic becomes
  undesirable.
- CI matrix is ubuntu + macos (no Windows).
- `cargo-deny` ignores one build-time-only advisory (see above); the shipped
  binary has no ignored vulnerabilities.

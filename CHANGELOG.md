# Changelog

## [0.2.0](https://github.com/Lolig4/castunion/compare/v0.1.0...v0.2.0) (2026-12-31)


### ⚠ BREAKING CHANGES

* rename everything to castunion and start versioning at 0.1.0
* rebrand to CastUnion for release (app id io.github.lolig4.castunion, castunion binary, pipeline, android lint)

### Features

* **airplay:** receive AirPlay music and screen mirroring ([0c381ca](https://github.com/Lolig4/castunion/commit/0c381cafd707dab7ffea0b40303b0cb7517d1837))
* **android:** adb switch for software video decoding ([9fae8f4](https://github.com/Lolig4/castunion/commit/9fae8f489948dd0bd7b20613bcf537def5ccfea4))
* **android:** adb-switchable log level and cast payload trace ([541f68c](https://github.com/Lolig4/castunion/commit/541f68c0655cdf62d638c8d138967c5f109d4bd0))
* **android:** Compose Material 3 receiver UI ([967492f](https://github.com/Lolig4/castunion/commit/967492fc8c0771b3110eb7d05c0a15dcd88a4020))
* **android:** native Media3 player ([99594e6](https://github.com/Lolig4/castunion/commit/99594e68c16b36b5b26b9b46b332e61bb45aa17d))
* **android:** new logo, TV banner with wordmark, adaptive icon ([8969e4b](https://github.com/Lolig4/castunion/commit/8969e4bd5f48b58c7c50764d37bfc9e9b9f5a15f))
* **apps:** add the Default Media Receiver ([8277a18](https://github.com/Lolig4/castunion/commit/8277a18392cffee8dcae01b1131f2b116fb0a25b))
* **cast-auth:** vendor castaway Google Cast device-auth ([6904aa7](https://github.com/Lolig4/castunion/commit/6904aa7f352b44c38e167a3beaef61839123be5c))
* **mirroring:** play AAC audio from Android phones ([33e3f04](https://github.com/Lolig4/castunion/commit/33e3f0493ee80854e3a19e622c3a0f43d1d8a0f1))
* **mirroring:** receive Android and Chrome screen casts ([0e2c809](https://github.com/Lolig4/castunion/commit/0e2c8098b547ef3b5f837e12aa123488c524f1ec))
* name receivers CastUnion ([64e9931](https://github.com/Lolig4/castunion/commit/64e9931bb37feb673cf57ca28a2998d41ff4bc1a))
* **tools:** emit vibecast certs.json from cast-replay's carved CKS table ([1a6c851](https://github.com/Lolig4/castunion/commit/1a6c85125dd72e2001f1021bdc7bdaa69ac7cf18))
* **youtube:** link phones with a TV code ([6bdf5f5](https://github.com/Lolig4/castunion/commit/6bdf5f579c141a4a5e9714f9cb31fd4c1636d7c1))
* **youtube:** name TV-code links CastUnion Code ([e7ee7a7](https://github.com/Lolig4/castunion/commit/e7ee7a73400f44b89374dc39abfd36f6cbff9103))
* **youtube:** reopen YouTube on start for linked phones ([d229fd4](https://github.com/Lolig4/castunion/commit/d229fd453700914d9408fe560907baa495ad332d))


### Bug Fixes

* clear clippy -D warnings (pinned ring provider, dead test accessor) ([c2b12d1](https://github.com/Lolig4/castunion/commit/c2b12d1d0fa2a9b956015fcff5e5a62d4f5bf819))
* **core:** hide idle background apps from senders ([e915e91](https://github.com/Lolig4/castunion/commit/e915e91b1c8824c3118f0f6351aa92f331754134))
* **core:** keep parallel sender connections, forward device volume, stop on failed load ([99480d5](https://github.com/Lolig4/castunion/commit/99480d53dd2ae86328d0de8c24edf4ef80c466fe))
* **mirroring:** end the stream when the sender disconnects ([7810ba6](https://github.com/Lolig4/castunion/commit/7810ba699a4a94545bdcfc9ab99429c3d7c44730))
* **mirroring:** keep late sound whole and leave the player at once ([619f9d9](https://github.com/Lolig4/castunion/commit/619f9d9cd9e17a57b533059d2a5232a90ef82966))
* report the device type as CastUnion ([6bf8a2f](https://github.com/Lolig4/castunion/commit/6bf8a2f5a0a754145ee4ece9a4e066825d9334d5))
* **tls:** accept Android senders by not offering P-384 ([bc0d809](https://github.com/Lolig4/castunion/commit/bc0d809b7e1518e91161a7ad9b59563125f9668e))
* **youtube:** use numeric AdaptationSet ids so ExoPlayer accepts the manifest ([e869461](https://github.com/Lolig4/castunion/commit/e869461cb71d747825286c2185a612e19a769cf1))


### Documentation

* architecture, upstream tracking, attribution, README ([a71ff9a](https://github.com/Lolig4/castunion/commit/a71ff9a7f1378406624dc15c69220e9c8945685e))
* **cast-auth:** reproducible AirReceiver carve + certs.json recipe ([876ce05](https://github.com/Lolig4/castunion/commit/876ce056956c841d04ef44c0e3b1803c73d8bc30))


### Miscellaneous

* rebrand to CastUnion for release (app id io.github.lolig4.castunion, castunion binary, pipeline, android lint) ([c07f1c3](https://github.com/Lolig4/castunion/commit/c07f1c3fc5137136c7c2a139cf62b6dc680b08c1))
* rename everything to castunion and start versioning at 0.1.0 ([dc0cbe4](https://github.com/Lolig4/castunion/commit/dc0cbe41dcf0045f8b3e9db90c35c03db9ec925e))

## [Unreleased] — CastUnion

CastUnion split off from [vibecast](https://github.com/emilsvennesson/vibecast)
as a standalone project: one universal Cast receiver for Android
(phone/tablet/TV/Fire TV), Windows, and Linux, unifying the vibecast Cast core
and builds, castaway's Google Cast device-auth, and UI work from
LeanCast/Hearth/FCast. Entries below are vibecast's history up to the split.

## [0.2.2](https://github.com/emilsvennesson/vibecast/compare/v0.2.1...v0.2.2) (2026-12-05)


### Features

* **android:** always-on receiver with log dashboard ([#132](https://github.com/emilsvennesson/vibecast/issues/132)) ([a647eb8](https://github.com/emilsvennesson/vibecast/commit/a647eb8f3c2dc59f98debe9d457f77f134557aa0))
* **ffi:** add log sink callback ([#131](https://github.com/emilsvennesson/vibecast/issues/131)) ([88b8a5c](https://github.com/emilsvennesson/vibecast/commit/88b8a5cc85fdbd4e5766c59ae1705ae2bb876c4f))


### Bug Fixes

* **platform:** wait out concurrent installation-id publication on read ([#134](https://github.com/emilsvennesson/vibecast/issues/134)) ([6eb242f](https://github.com/emilsvennesson/vibecast/commit/6eb242fa7f324839c0f2d653c12aa7329f3f750e))

## [0.2.1](https://github.com/emilsvennesson/vibecast/compare/v0.2.0...v0.2.1) (2026-12-05)


### Features

* **kodi:** selectable player settings and HDMI HDCP reporting ([#127](https://github.com/emilsvennesson/vibecast/issues/127)) ([91176bf](https://github.com/emilsvennesson/vibecast/commit/91176bf57703a4facd116dbe3eb4d140dd29f6e3))


### Bug Fixes

* **primevideo:** update to Amazon's current receiver protocol ([#126](https://github.com/emilsvennesson/vibecast/issues/126)) ([f17f0f1](https://github.com/emilsvennesson/vibecast/commit/f17f0f17afdbf2a5728940f16932c7ae428cc997))
* **release:** enable force-tag-creation for draft releases ([#106](https://github.com/emilsvennesson/vibecast/issues/106)) ([4cde20b](https://github.com/emilsvennesson/vibecast/commit/4cde20b3f49b296debec8cb9a2badb51c7bae940))

## [0.2.0](https://github.com/emilsvennesson/vibecast/compare/v0.1.0...v0.2.0) (2026-09-27)


### ⚠ BREAKING CHANGES

* **settings:** add typed per-player app settings ([#76](https://github.com/emilsvennesson/vibecast/issues/76))

### Features

* **dazn:** add DAZN app provider ([#94](https://github.com/emilsvennesson/vibecast/issues/94)) ([d6061c0](https://github.com/emilsvennesson/vibecast/commit/d6061c0f5ebfdf6f9248a8364ed91475a6d623f0))
* **settings:** add typed per-player app settings ([#76](https://github.com/emilsvennesson/vibecast/issues/76)) ([bdc8cdb](https://github.com/emilsvennesson/vibecast/commit/bdc8cdb469cd429f351425ccb8c0b83e21bb5dc5))
* **tools:** standalone Cast dev tooling + primitives FFI facade ([#73](https://github.com/emilsvennesson/vibecast/issues/73)) ([e334de9](https://github.com/emilsvennesson/vibecast/commit/e334de954c578a4e86dca8627fc9eb04a16104e2))
* **youtube:** add optional SponsorBlock skipping ([#78](https://github.com/emilsvennesson/vibecast/issues/78)) ([1f89fba](https://github.com/emilsvennesson/vibecast/commit/1f89fba49289be2d9e88824a4140a5cbbb2a341c))
* **youtube:** YouTube receiver app with adaptive DASH streaming ([#74](https://github.com/emilsvennesson/vibecast/issues/74)) ([872c901](https://github.com/emilsvennesson/vibecast/commit/872c9015231608def674657ad81f2c8c5879df17))


### Bug Fixes

* **ci:** correct Android path filter; document CI/CD in AGENTS.md ([#69](https://github.com/emilsvennesson/vibecast/issues/69)) ([250bd67](https://github.com/emilsvennesson/vibecast/commit/250bd676aea9bbfa408ad273950d9039d1adab71))
* **discovery:** stable per-player identity and base-only mDNS advertisement ([#72](https://github.com/emilsvennesson/vibecast/issues/72)) ([8af03f6](https://github.com/emilsvennesson/vibecast/commit/8af03f67d98dc6abea274c365bfb6bb613bdaa57)), closes [#49](https://github.com/emilsvennesson/vibecast/issues/49)
* **platform:** widen concurrent installation-id creation retry window ([#102](https://github.com/emilsvennesson/vibecast/issues/102)) ([4a73ca9](https://github.com/emilsvennesson/vibecast/commit/4a73ca985b10563f7a213b23dcec5fb78bff20da))
* **youtube:** playable streams via ANDROID client + Lounge control fixes ([#97](https://github.com/emilsvennesson/vibecast/issues/97)) ([c46d05d](https://github.com/emilsvennesson/vibecast/commit/c46d05dc9b451e328f6aafb91b1eff676b55eec8))
* **youtube:** session parity with a real Cast device (Now playing, reconnect, bot check) ([#98](https://github.com/emilsvennesson/vibecast/issues/98)) ([85c8074](https://github.com/emilsvennesson/vibecast/commit/85c807402cdce388182cf5e82a08e980bc14c9b9))
* **youtube:** stop Lounge discovery request loop ([#77](https://github.com/emilsvennesson/vibecast/issues/77)) ([b4616f8](https://github.com/emilsvennesson/vibecast/commit/b4616f8f399be706a1409ed21922aa2df892e303))


### Documentation

* rewrite README and Android README ([#99](https://github.com/emilsvennesson/vibecast/issues/99)) ([4a5acb8](https://github.com/emilsvennesson/vibecast/commit/4a5acb8f243d38881b76febb66da053cc10dde8d))

## [0.1.0](https://github.com/emilsvennesson/vibecast/releases/tag/v0.1.0) (2026-07-09)

Initial release of **vibecast** — a native Google Cast receiver written in Rust
that turns any computer into a Chromecast.

### Features

* Full CastV2 TLS protocol: device authentication, heartbeat, and the receiver
  namespace.
* Advertises as a Chromecast over mDNS and the eureka `/setup/eureka_info`
  HTTP/HTTPS endpoints.
* **Per-player receivers** — each connected player (browser Shaka page, Kodi
  add-on, native frontend) registers its capabilities and gets its own dedicated
  Cast device advertising that player's real DRM systems, codecs, resolution,
  HDR, and HDCP.
* Embedded Shaka Player bridge over HTTP/WebSocket with DRM license and
  DASH/HLS manifest proxying + normalization.
* Bundled apps: SVT Play, TV4 Play, Viaplay, and Prime Video.
* Desktop server (the `castunion` CLI, Linux/macOS) and a native Android TV
  frontend via a UniFFI facade.
* Kodi add-on client for boxes that prefer Kodi's player.

### Artifacts

* Linux binaries (`x86_64`, `aarch64`) and a macOS binary (Apple Silicon).
* Multi-arch container image on GHCR (`linux/amd64`, `linux/arm64`).
* Signed Android APK.
* Homebrew formula (`brew install emilsvennesson/vibecast/vibecast`).

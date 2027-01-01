# CI/CD

CastUnion has a single GitHub Actions workflow, **`.github/workflows/packages.yml`**,
modelled on the nominal build pipeline. Everything it does is also runnable
locally through `cargo xtask` — the workflow runs the *same code* a developer
runs, so "works on my machine" and "works in CI" cannot drift.

## The workflow

| Trigger | What runs |
| --- | --- |
| `pull_request` | `check` (fmt + clippy + test + `cargo deny`) and a debug-signed APK. |
| `workflow_dispatch` | Every package, left as downloadable artifacts. No release. |
| tag `vX.Y.Z` | `check`, then all packages; a GitHub release is published. |

Third-party actions are pinned to commit SHAs (with a `# vX.Y.Z` comment).
Dependency auto-updates (Dependabot) are **off** for now — update deps by hand.

### Jobs

- **check** — `cargo fmt --all --check`, `cargo clippy --workspace --all-targets
  --all-features --locked -D warnings`, `cargo test --workspace --all-features
  --locked`, `cargo deny check`.
- **linux** (matrix: debian / fedora / arch) — `cargo xtask package <kind>`
  builds and test-installs the package in a container of that distribution, and
  also emits a distro-agnostic `.tar.gz`. Build images + caches are kept in the
  Actions cache and as GHCR images of the owner (see the two composite actions in
  `.github/actions/`), so a re-run compiles only what changed.
- **windows** — `cargo xtask package windows` (MinGW, statically linked) builds
  `castunion-install-windows-x86_64.exe` + a zip; the step then installs and
  uninstalls it to prove both work.
- **macos** — `cargo xtask package macos` builds a `.pkg` + a `.tar.gz` (Apple
  Silicon). It waits for nothing; the release does not wait for it.
- **android** — `cargo xtask package android` builds the APK. On a tag or a
  manual run it is signed with the release key (secrets below), and the job fails
  if the certificate is not the one of the earlier releases (`APK_CERTIFICATE`);
  on a PR it is signed with the debug key.
- **release** — on a tag, publish the release with the Linux packages.
- **release-windows** / **release-macos** / **release-android** — add the other
  packages, each when its own build is done. `.github/scripts/add-to-release.sh`
  rewrites `castunion-SHA256SUMS.txt` (the install scripts fetch it) from the
  checksums GitHub keeps, so they can run at the same time.
- **tidy** — drop this run's caches and all but the newest build image/cache per
  kind.

A release takes its build caches only from an earlier release of this repository,
never from a pull request: its code would end up in the packages. A cache that
cannot be stored does not fail the build. Pushing a tag again stops the run of its
last push.

## Releasing

Manual and tag-driven — no release-please, no container image, no Homebrew tap:

1. Bump the version in `Cargo.toml` (`[workspace.package].version`, inherited by
   every crate) and `appVersionName` in `android/app/build.gradle.kts`.
2. Add a `## X.Y.Z` section to `CHANGELOG.md` — its body becomes the release
   notes.
3. Commit, then push the tag `vX.Y.Z`.

`cargo xtask check-version vX.Y.Z` (run in the `linux` job) fails the build
unless the tag, `Cargo.toml` and `CHANGELOG.md` all agree, so a mistagged release
stops before it publishes anything.

### Published artifacts

- Linux: `castunion-linux-x86_64.{deb,rpm,pkg.tar.zst,tar.gz}`
- Windows: `castunion-install-windows-x86_64.exe`, `castunion-windows-x86_64.zip`
- macOS (Apple Silicon): `castunion-macos-aarch64.{pkg,tar.gz}`
- Android: `castunion-android.apk` (release-signed)
- `castunion-SHA256SUMS.txt`

## Build images

`packaging/build-images` holds a date. The compilers/libraries baked into the
distro build images stay fixed until that date changes, so releases keep hitting
their build cache. `cargo xtask update-images` bumps it to today (the next build
then rebuilds the images and recompiles once); `cargo xtask check-version` warns
when the images are older than 30 days.

## Required secrets

| Secret | Used by | Notes |
| --- | --- | --- |
| `ANDROID_KEYSTORE_BASE64` | android (tags) | base64 of the release keystore (`.jks`) |
| `ANDROID_KEYSTORE_PASSWORD` | android (tags) | keystore password |
| `ANDROID_KEY_ALIAS` | android (tags) | signing key alias |
| `ANDROID_KEY_PASSWORD` | android (tags) | key password |
| `CERTS_JSON_PASSPHRASE` | android/linux/windows/macos | decrypts `packaging/certs.json.gz.enc` so the bundled manifest is baked into artifacts |
| `GITHUB_TOKEN` | linux/release | automatic; GHCR build-image push + release upload |

The Android keystore is stable across releases — losing it blocks future signed
upgrades. Keep the `.jks` + passwords somewhere safe.

Every build job decrypts `packaging/certs.json.gz.enc` with
`CERTS_JSON_PASSPHRASE` and bakes the device-auth manifest (`certs.json`) into
the artifact via `castunion-bundled-certs`, so a downloaded release works out of
the box; the receiver still prefers an operator-provided `certs.json` when one
exists (see `docs/CAST-AUTH.md`). Without the passphrase (e.g. the `check` job
or a fork without the secret) nothing is embedded and the build is unchanged.

## Running the equivalent checks locally

| Check | Command |
| --- | --- |
| Format | `cargo fmt --all --check` |
| Lint | `cargo clippy --workspace --all-targets --all-features -- -D warnings` |
| Tests | `cargo test --workspace --all-features` (or `cargo nextest run --all-features`) |
| Supply chain | `cargo deny check` |
| Android | `cd android && ./gradlew :app:assembleDebug lintDebug ktlintCheck detekt` |
| Install for yourself | `cargo xtask install` (→ `~/.local/bin/castunion`) |
| Your own Linux package | `cargo xtask package --local` |
| All packages | `cargo xtask package` (needs podman or docker) |
| Lint workflow | `actionlint .github/workflows/packages.yml` |

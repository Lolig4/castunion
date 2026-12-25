TASK: Write a new README.md for this project at /home/urias/Documents/Repos/castunion, and add a short top note to CHANGELOG.md. You may ONLY edit `README.md` and `CHANGELOG.md` (both at repo root). Do NOT touch `crates/`, `android/`, `Cargo.toml`, `NOTICE`, `docs/`, or `.github/`. Do NOT run git commit/push. Do NOT run any build.

CONTEXT: "CastUnion" is a standalone project (not a fork) that unifies six upstream casting projects into one app: an Android app (phone/tablet/TV/Fire TV) plus Windows and Linux builds, acting as a universal Cast receiver. It is based on the "vibecast" Rust Cast receiver as its backbone and adds Google Cast device-auth from "castaway" and UI from LeanCast/Hearth/FCast.

READ FIRST (for accurate facts — do not invent features):
- /home/urias/Documents/Repos/castunion/docs/CASTUNION-ARCHITECTURE.md (the authoritative plan, the component->source mapping, AND the honest "Google Cast auth reality" section — reflect that honestly)
- /home/urias/Documents/Repos/castunion/AGENTS.md (build commands: `cargo run -p vibecast-cli` for desktop; the Android cargo-ndk + gradle commands; CI workflows)
- The current README.md (to see the existing build/run instructions you can adapt)

WRITE a README.md with these sections:
1. Title "CastUnion" + one-line description: a free, open-source universal Cast receiver — one app for Android (phone/tablet/TV/Fire TV), Windows, and Linux.
2. "What it is" — a standalone project combining the best of vibecast (Cast core + multi-platform builds), castaway (Google Cast device-auth), and UI from LeanCast/Hearth/FCast. Link to docs/CASTUNION-ARCHITECTURE.md and docs/ATTRIBUTION.md.
3. "Platforms" — Android (APK), Linux (x86_64/aarch64), Windows. Note macOS inherited from the base but secondary.
4. "The Google Cast authentication reality" — a short, honest subsection: stock phone apps (YouTube/Google Home) require Google-issued device credentials; out of the box only auth-skipping clients (VLC, pychromecast) cast; to cast from stock apps the user supplies a certs.json (vibecast path) or carve material. Summarize from the architecture doc's auth section. Do NOT overpromise.
5. "Build" — desktop: `cargo run -p vibecast-cli` (binary `vibecast`), `cargo build -p vibecast-cli --release`. Android: the cargo-ndk per-ABI build + `cd android && ./gradlew :app:assembleDebug` (copy exact commands from AGENTS.md). Mention JDK 17, Android NDK r28+, cargo-ndk.
6. "Credits" — point to NOTICE and name the six upstream projects with links (vibecast, castaway, LeanCast, Hearth, FCast, PhairPlay). All MIT/Apache-2.0.
7. "License" — the project is MIT/Apache-2.0 aggregate; see NOTICE.

Keep it concise and accurate. Then prepend a short "## [Unreleased] — CastUnion" entry to CHANGELOG.md noting the project was forked-off from vibecast as a standalone unification. At the end, list the files you changed.

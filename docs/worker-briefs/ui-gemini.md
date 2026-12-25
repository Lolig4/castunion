TASK: Build a new Jetpack Compose + Material 3 UI for the Android app in this repo (/home/urias/Documents/Repos/castunion). You are the ONLY worker allowed to touch the `android/` directory. Do NOT touch `crates/`, `Cargo.toml`, `README.md`, `NOTICE`, or `.github/`. Do NOT run git commit/push. Do NOT run gradle builds (the machine's RAM is busy) — only write code; it will be built later.

CONTEXT: This app is a Google Cast receiver (rebranded from "vibecast"). The user-visible product name is "CastUnion". Keep the Kotlin package `com.vibecast.receiver` unchanged (renaming it breaks the cargo-ndk/UniFFI build wiring). Only change user-visible strings/app name to "CastUnion".

READ FIRST:
- /home/urias/Documents/Repos/castunion/docs/CASTUNION-ARCHITECTURE.md
- The existing Android app you are replacing the UI of:
  - android/app/src/main/kotlin/com/vibecast/receiver/MainActivity.kt (current XML-based dashboard)
  - android/app/src/main/kotlin/com/vibecast/receiver/ReceiverState.kt (exposes `current.connectionHint`, `setListener`)
  - android/app/src/main/kotlin/com/vibecast/receiver/ReceiverLog.kt (exposes `snapshot()`, `setListener`)
  - android/app/src/main/kotlin/com/vibecast/receiver/CastReceiverService.kt (exposes `start(context)`)
  - android/app/src/main/res/layout/activity_main.xml, values/{colors,strings,themes}.xml
  - android/app/build.gradle.kts and android/gradle/libs.versions.toml (add Compose + Material3 deps here)

CRIB THE DESIGN (read-only) from these cloned projects:
- /home/urias/Documents/Repos/castunion-src/leancast — the BEST dashboard: big focusable cards, a hero card with the device name + connection hint + quick-start steps, a status pill (READY/ONLINE), a Preferences column (Device Name/Rename, Launch at Startup, language, service online/offline). Look at app/src/main/res and the screenshots in docs/screenshots.
- /home/urias/Documents/Repos/castunion-src/Hearth — the color theme. Use its "wine" palette as an optional dark theme. Exact hex values: background_dark #120D10, background_surface #241B21, background_surface_elevated #38252F, divider #49313E, text_primary #FFF4EB, text_secondary #D3BDC5, accent #F2A4BB, accent_pressed #71334B, focus_ring #FFBDCF, status_running #A4D8B2, status_stopped #FFA69E. Also look at Hearth's NowPlayingScreen.kt and PlaybackControlsView.kt for a now-playing layout.
- /home/urias/Documents/Repos/castunion-src/fcast/receivers/android — the QR-connect idle screen idea (logo + "waiting for a connection" + a card with connection details). You don't need a real QR generator unless trivial; a connection-info card is enough.

DELIVER (all under android/, package com.vibecast.receiver):
1. A Compose dependency setup: enable `buildFeatures { compose = true }`, add Compose BOM + material3 + activity-compose + lifecycle-runtime-compose to libs.versions.toml and app/build.gradle.kts. Set the Compose compiler plugin (Kotlin 2.x `org.jetbrains.kotlin.plugin.compose`). Match the existing Kotlin/AGP versions in the catalog.
2. A Material 3 dark theme (ui/theme/Theme.kt, Color.kt, Type.kt) with the Hearth wine palette as the default dark color scheme, TV-friendly (large touch/focus targets).
3. A HomeScreen composable: a hero card showing the device name and the connection hint from ReceiverState, a row of protocol/status cards (at least "Google Cast — advertising/ready"), a quick-start steps card, and a collapsible/secondary area showing the ReceiverLog tail. Follow LeanCast's dashboard layout feel.
4. Rewrite MainActivity to be a ComponentActivity using setContent { CastUnionTheme { HomeScreen(...) } }, driven by a small ViewModel or remembered state that observes ReceiverState/ReceiverLog via their existing setListener callbacks (convert the listener callbacks into Compose State). Still call CastReceiverService.start(this) on create (always-on behavior).
5. Update strings.xml (app_name -> "CastUnion") and the launcher label/banner label. Remove the now-unused activity_main.xml only if nothing else references it.

Keep it buildable and idiomatic. Match existing code style. Verify your Kotlin compiles by reasoning, not by running gradle. At the end, list every file you created/changed and note anything you couldn't wire up.

# CastUnion — Architektur & Worker-Vertrag

Working title **CastUnion** (umbenennbar). Ziel: **eine** App als universeller
Cast-/Mirroring-Empfänger — Android (Handy, Tablet, TV, Fire TV) plus Windows- und
Linux-Builds — die die besten Teile von sechs Projekten vereint.

Dies ist ein **eigenständiges Projekt**, kein Fork. Basis ist vibecast (es löst als
einziges "Rust-Cast-Core auf Android via UniFFI + cargo-ndk" und baut schon
APK + Linux + Windows + macOS). Alle Lizenzen sind permissiv (MIT / Apache-2.0).

## Herkunft der Teile

| Teil | Quelle | Lizenz |
|---|---|---|
| Rückgrat: Rust-Cast-Core, UniFFI, Android/Win/Linux-Builds, Discovery, Player-Bridge | **vibecast** (Nils Emil Svensson) | MIT |
| Google-Cast-Geräteauth (Replay-Mechanismus, 2 Identitäten, CRL, Rotation) | **castaway** `cast-replay` + `crypto-cast-auth` (Chaz Schlarp) | MIT |
| DLNA/UPnP-Empfang (später) | **castaway** `proto-dlna` / **leancast** | MIT / Apache-2.0 |
| AirPlay-Empfang (`castunion-airplay`) | **castaway** `proto-airplay` | MIT |
| FairPlay-Schlüssel (`castunion-playfair`, Feature `fairplay`) | **castaway** `crypto-playfair` / UxPlay `playfair` | **GPL-3.0** |
| UI: Dashboard, Player-OSD | **LeanCast** (addozhang) | Apache-2.0 |
| UI: Theme/Wein-Palette, Now-Playing | **Hearth** (2archiver) | Apache-2.0 |
| UI: QR-Connect-Screen | **FCast** (FUTO) | MIT |

Jede Übernahme wird in `NOTICE` namentlich zugeordnet.

## Die Realität der Google-Cast-Auth (wichtig, nicht umgehbar)

Handy-Apps und Chrome prüfen eine von Google ausgestellte **Geräte-Zertifikatskette**.
Niemand ohne Google-Hardware hat den passenden privaten Schlüssel. Alle freien
Empfänger *replayen* deshalb Signaturen aus fremden Produkten (AirReceiver/AirServer).

- castaways `cast-replay` enthält den **Mechanismus**, aber **kein** Zertifikatsmaterial:
  `has_bundled_identity() == false`, die `.sqlite`-Fixtures sind unter einem
  gecarvten Schlüssel verschlüsselt. Das Material entsteht bei castaway erst beim
  Nix-Build aus nicht-öffentlichen Carve-Tools + gepinnten Installern.
- Auf dieser Maschine liegt **kein** Carve-Material (geprüft 2026-12-25).

**Folge:** Out of the box casten nur Clients, die die Auth überspringen (VLC,
pychromecast). Für YouTube/Google Home braucht es Credentials. Zwei Wege:
1. **certs.json** (castunion-Weg, bereits unterstützt): von einem echten Gerät /
   AirReceiver geerntetes Manifest, per adb in den App-Datenordner gelegt.
2. **Carve** (castaway-Weg): AirReceiver-/AirServer-Installer + Carve-Skripte → gebündelte Identität.

CastUnion portiert den `cast-replay`-Mechanismus **und** behält den certs.json-Weg.
Ohne Credentials ist es ein voll funktionierender Cast-Empfänger für auth-lose Sender;
mit Credentials casten auch Handy-Apps — bis Google die Identität sperrt.

## Crate-/Modul-Layout (Ziel)

```
castunion/
  Cargo.toml                 # Workspace (Sonnet erweitert members + [patch])
  crates/
    castunion-*               # vom Rückgrat übernommen (vorerst Namen behalten)
    castunion-cast-auth/     # NEU: castaways cast-replay + crypto-cast-auth, Nix-frei
    castunion-security/       # erhält einen AuthProvider-Trait (certs.json ODER cast-auth)
    castunion-ffi/            # UniFFI-Fassade (unverändert lassen, nur bei Bedarf erweitern)
  android/                   # Android-App (Gemini: neue Compose/M3-UI)
  packaging/, docker/, .github/  # Win/Linux/APK-Builds, CI (DeepSeek: anpassen)
  NOTICE, docs/              # Zuordnung/Doku (DeepSeek)
```

## Frozen interfaces (Worker arbeiten dagegen, nicht daran vorbei)

### 1. Device-Auth-Provider (Sonnet besitzt crates/)
`castunion-security` bekommt einen Trait, den sowohl der bestehende certs.json-Store
als auch der neue cast-auth-Provider erfüllen. Bestehende ö.API von
`castunion-security` (CertificateStore, CertResolver, server_config, CertificateBundle)
**bleibt**; der cast-auth-Weg ist additiv und über Fallback eingebunden
(cast-auth wenn `has_bundled_identity()`, sonst certs.json). Keine Signatur der
FFI (`ServerConfig`, `ReceiverHandle`, `ReceiverObserver`) brechen.

### 2. UI-State (Gemini besitzt android/)
Die UI liest **nur** aus dem bestehenden Observer/State, der schon existiert:
`ReceiverState` (connectionHint etc.), `ReceiverLog`, `CastReceiverService`,
`ReceiverObserver` (FFI). Kotlin-Package ist `io.github.lolig4.castunion`
(kein Umbenennen der Package — bricht die cargo-ndk/UniFFI-Verdrahtung). Nur
der **sichtbare** App-Name/Strings werden "CastUnion". Neue Compose-UI ersetzt
die XML-Activity; Service/FFI-Anbindung bleibt.

### 3. Doku/CI (DeepSeek, nur Wurzel-Dateien)
DeepSeek fasst `NOTICE`/Attribution, `README.md`, CI-Workflows an — **nie**
`crates/` oder `android/app/src` (Kollision).

## Kein Umbenennen der Rust-Crate-/Kotlin-Package-Namen in Runde 1
Das interne `castunion-`-Crate-Präfix bleibt vorerst; die Android-App-ID ist
`io.github.lolig4.castunion`, damit die
funktionierende Build-Verdrahtung nicht bricht. Globales Rebranding ist eine
eigene, spätere Runde.

## Build-/RAM-Disziplin
Der f3d-Konverter des Users belegt die `f3d.slice` (bis 47 G). Schwere Builds
(cargo-ndk, Gradle) **nur** über `systemd-run --user --scope --slice=f3d.slice`,
einzeln, und erst wenn Platz ist. Worker schreiben Code; Vollbuilds am Ende.

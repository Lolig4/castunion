# Upstream baselines

CastUnion is assembled from six upstream projects. This file pins the **exact
commit** each part was taken from, so future upstream commits can be reviewed and
useful functionality cherry-picked. Update the SHA here whenever we re-sync a part.

| Upstream | Role in CastUnion | Branch | Baseline commit | Date |
|---|---|---|---|---|
| [vibecast](https://github.com/emilsvennesson/vibecast) | Backbone: Rust Cast core, UniFFI, Android/Win/Linux builds | `main` | `7ce47afde0dc7f9f80a66aa65719ec4fee5bbe6f` | 2026-12-21 |
| [castaway](https://github.com/schlarpc/castaway) | Google Cast device-auth (`cast-replay`, `crypto-cast-auth`, `castaway-paths`, `cast-registry`), screen mirroring (`castunion-apps-mirroring` from `proto-cast`), AirPlay (`castunion-airplay`, `castunion-playfair` from `proto-airplay`, `crypto-fairplay`, `crypto-playfair`), `mdns-sd` patch | `main` | `0cfc7ae8bb65bfc7b08e860176a45178dd322560` | 2026-12-22 |
| [LeanCast](https://github.com/addozhang/leancast) | UI: dashboard + player OSD (design reference) | `main` | `319fdc34b0552569fe6037e8c44677613c47ca66` | 2026-12-25 |
| [Hearth](https://github.com/2archiver/Hearth) | UI: wine theme + now-playing (design reference) | `main` | `6e97cd8ad2aa2fa194ad9e32bf85d7f992eb51f9` | 2026-12-24 |
| [FCast](https://github.com/futo-org/fcast) | UI: QR connect screen (design reference) | `master` | `f5a029b3f147d37515711c4b1d0e97a3ab01cac3` | 2026-12-16 |
| [PhairPlay](https://github.com/mazer666/PhairPlay) | Ancestor of Hearth (AirPlay/DLNA), future reference | `main` | `558d05fa86f3b8448e1dcdc622887459c691eda7` | 2026-12-02 |

## Checking for upstream updates

Each upstream is wired as a git remote `upstream-<name>` (URLs only; no history is
fetched until you ask for it). To review what changed since our baseline:

```sh
git fetch upstream-vibecast          # or upstream-castaway, upstream-leancast, ...
# commits landed upstream since our baseline:
git log --oneline 7ce47afde0dc7f9f80a66aa65719ec4fee5bbe6f..upstream-vibecast/main
# narrow to an area we care about:
git log --oneline 7ce47afde..upstream-vibecast/main -- crates/castunion-cast
# inspect one commit's diff before deciding to port it:
git show <sha>
```

Branches per remote: vibecast/castaway/leancast/Hearth/PhairPlay use `main`,
fcast uses `master`.

## Porting workflow

1. Fetch the relevant `upstream-<name>` and `git log baseline..remote/branch`.
2. For a useful change, read `git show <sha>` — decide whether the functionality
   fits CastUnion's architecture (`docs/CASTUNION-ARCHITECTURE.md`).
3. Re-implement or cherry-pick into our tree (paths differ from upstream), test,
   commit with a one-line message.
4. **Bump the baseline SHA in the table above** to the upstream commit you synced
   up to, so the next review starts from there.

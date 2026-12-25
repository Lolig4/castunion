TASK: Create a complete, accurate attribution/NOTICE for this project at /home/urias/Documents/Repos/castunion. You may ONLY create/edit `NOTICE` (new file at repo root) and `docs/ATTRIBUTION.md`. Do NOT touch `crates/`, `android/`, `Cargo.toml`, `README.md`, or `.github/`. Do NOT run git commit/push.

CONTEXT: "CastUnion" is a standalone project that combines code and design from six upstream projects. Read /home/urias/Documents/Repos/castunion/docs/CASTUNION-ARCHITECTURE.md for the mapping of which part comes from where.

The six upstream projects, their licenses (verify by reading each LICENSE at the path given), authors, and repo URLs:
- vibecast — base/backbone (Rust Cast core, UniFFI, Android/Win/Linux builds). MIT. Author: Nils Emil Svensson. https://github.com/emilsvennesson/vibecast . LICENSE at /home/urias/Documents/Repos/castunion-src/vibecast/LICENSE
- castaway — Google Cast device-auth (cast-replay, crypto-cast-auth). MIT. Author: Chaz Schlarp. https://github.com/schlarpc/castaway . LICENSE at /home/urias/Documents/Repos/castunion-src/castaway/LICENSE
- LeanCast — UI (dashboard, player OSD). Apache-2.0. Author: addozhang. https://github.com/addozhang/leancast . LICENSE at /home/urias/Documents/Repos/castunion-src/leancast/LICENSE
- Hearth — UI (theme, now-playing). Apache-2.0. Author: 2archiver. https://github.com/2archiver/Hearth . LICENSE at /home/urias/Documents/Repos/castunion-src/Hearth/LICENSE
- FCast — UI (QR connect screen idea). MIT. Author: FUTO. https://github.com/futo-org/fcast . LICENSE at /home/urias/Documents/Repos/castunion-src/fcast/LICENSE
- PhairPlay — ancestor of Hearth (AirPlay/DLNA). Author: mazer666. https://github.com/mazer666/PhairPlay . Check license at /home/urias/Documents/Repos/castunion-src/PhairPlay/LICENSE

DELIVER:
1. `/home/urias/Documents/Repos/castunion/NOTICE`: an aggregated notices file. For EACH upstream project: a section with project name, author, source URL, license name, and the FULL verbatim copyright line + license text as required (MIT: reproduce the copyright + permission notice; Apache-2.0: reproduce the required NOTICE/attribution statement and point to the Apache-2.0 license text). Read each upstream LICENSE file to copy the exact copyright holders and years. For Apache-2.0 projects, include the standard "Licensed under the Apache License, Version 2.0" attribution block.
2. `/home/urias/Documents/Repos/castunion/docs/ATTRIBUTION.md`: a human-readable table of which CastUnion component derives from which upstream project (use the mapping table in CASTUNION-ARCHITECTURE.md), plus a short paragraph that all upstreams are permissively licensed (MIT/Apache-2.0) and compatible.

Be precise: copy exact names/years from the actual LICENSE files, do not invent them. At the end, list the files you created and confirm each upstream's license + copyright holder as you read them.

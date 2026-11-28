# Documentation

Every document in this directory, grouped by the question it answers. All paths are relative to
the repository root. The top-level [`README.md`](../README.md) is the short tour;
[`AGENTS.md`](../AGENTS.md) holds the working rules for agents and maintainers.

## Start here

| Document | What it covers |
|---|---|
| [`architecture.md`](architecture.md) | Crate graph, contract types and the global code rules. |
| [`history/README.md`](history/README.md) | The port's phases and lanes, the removed Swift CLI, and the historical records below. |

## Connection, protocol and simulator

| Document | What it covers |
|---|---|
| [`fit4-connection-flow.md`](fit4-connection-flow.md) | The Fit 4's observed discover → pair → authenticate → account sequence, its quirks versus Gadgetbridge, and the credential lifecycle. |
| [`helper-protocol.md`](helper-protocol.md) | The NDJSON protocol spoken by the macOS Bluetooth helper and by `huabridge-sim-helper`. |
| [`sim.md`](sim.md) | The virtual watch: scenarios, dataset, replay files and what it deliberately does not implement. |
| [`debugging.md`](debugging.md) | Diagnostic tools (`diagnose`, trace, PacketLogger, `bluetoothd` logs) and how each failure stage presents. |
| [`sync-timing.md`](sync-timing.md) | The opt-in timing for health sync, the benchmark recipe, the payload split and the desktop's per-area checkpoints. |

## Data areas

| Document | What it covers |
|---|---|
| [`data/README.md`](data/README.md) | Index of the data areas, capability gates and `fetch` options. |
| [`data/capabilities.md`](data/capabilities.md) | Service, command and expanded-capability discovery, and which readers apply. |
| [`data/device.md`](data/device.md) | Device information on service `0x01`: product, firmware, battery and status. |
| [`data/activity.md`](data/activity.md) | Daily totals and per-minute steps, calories, distance, heart rate, SpO₂ and resting heart rate on service `0x07`. |
| [`data/sleep.md`](data/sleep.md) | Basic light/deep sleep periods; TruSleep lives under Files. |
| [`data/workouts.md`](data/workouts.md) | Workout summaries, sample series, pace, SpO₂, laps and VO₂max on service `0x17`. |
| [`data/files.md`](data/files.md) | File downloads on `0x2C` (new) and `0x0A` (old), including TruSleep and raw files. |
| [`data/p2p.md`](data/p2p.md) | The P2P data dictionary on service `0x34`: skin temperature, HRV, emotion and sleep apnea. |
| [`data/other.md`](data/other.md) | Alarms, watchfaces, apps, music, contacts and DataSync configuration. |
| [`data/music-upload.md`](data/music-upload.md) | The `28` file transfer and `25/09` metadata path for uploading one track. |
| [`data/watchfaces.md`](data/watchfaces.md) | `27` reads, the `28` install layout, activate/delete rules and the fetch question. |
| [`data/fit4-observed.md`](data/fit4-observed.md) | Everything measured on the test Watch Fit 4 in November 2026, including its quirks. |
| [`data/samples.md`](data/samples.md) | Where `fetch` stores a run (`samples/`), and why that directory is never committed or shared. |

## Device support

| Document | What it covers |
|---|---|
| [`devices/README.md`](devices/README.md) | The device registry, support tiers, model ids, transports and SDP services. |
| [`devices/verification.md`](devices/verification.md) | The runbook for promoting one registry row from untested to verified: authorization, report, trace rules, per-area reads and evidence. |

## Desktop app

| Document | What it covers |
|---|---|
| [`desktop-music-sources.md`](desktop-music-sources.md) | How the Music screen is split, how a provider connector plugs in, and the watch limits every source must respect. |
| [`desktop-youtube-source.md`](desktop-youtube-source.md) | The YouTube & Music source: reading playlists with the user's `yt-dlp`, MP3 conversion, the local library and transfers. |
| [`desktop-spotify-source.md`](desktop-spotify-source.md) | The Spotify source: public-playlist metadata through the user's `spotdl`, then the shared YouTube download runner. |
| [`desktop-apple-music-source.md`](desktop-apple-music-source.md) | The Apple Music source: public playlist/album parsing and matching every track on YouTube. |
| [`desktop-drag-drop.md`](desktop-drag-drop.md) | Dropping a public provider link onto the Music screen, and why dragged files are refused. |
| [`desktop-sync-selection.md`](desktop-sync-selection.md) | What the top bar's sync selection means, how it is stored and which choices are deliberate. |
| [`desktop-startup-reconnect.md`](desktop-startup-reconnect.md) | The remembered live watch, what is stored, and the single startup reconnect check. |
| [`desktop-map-tiles.md`](desktop-map-tiles.md) | When the workout route map may contact a tile server, the provider promise, and the offline limits. |
| [`desktop-colour.md`](desktop-colour.md) | The colour system: neutrals for structure, colour only for meaning, and where the values live. |

## Live verification

| Document | What it covers |
|---|---|
| [`music-verification.md`](music-verification.md) | The checks kept out of the offline gate: helper-boundary upload timing and the Spotify/Apple Music smokes. |

## History

| Document | What it covers |
|---|---|
| [`history/lane-ownership.md`](history/lane-ownership.md) | The original lane split of the Rust port; historical only. |
| [`history/porting-map.md`](history/porting-map.md) | Where every old Swift file and test landed in Rust, and the Gadgetbridge Java files that specify it. |
| [`history/data-reader-plan.md`](history/data-reader-plan.md) | The executed plan for turning the pairing CLI into a data reader. |
| [`history/investigation-2026-11.md`](history/investigation-2026-11.md) | Chronological record of how SDP and pairing were debugged, and why each guard or workaround exists. |

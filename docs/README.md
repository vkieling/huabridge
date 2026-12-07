# Documentation

Every document in this directory, grouped by the question it answers. All paths are relative to
the repository root. The top-level [`README.md`](../README.md) is the short tour;
[`AGENTS.md`](../AGENTS.md) holds the working rules for agents and maintainers.

## Start here

| Document | What it covers |
|---|---|
| [`architecture.md`](architecture.md) | Crate graph, project layout, contract types and the global code rules. |
| [`building.md`](building.md) | Host tools, building the CLI wrapper and the desktop bundle, and the offline gate. |
| [`cli.md`](cli.md) | The full `huabridge-cli` command reference, simulator scenarios, trace, and the data areas `fetch` reads. |
| [`privacy.md`](privacy.md) | Network access, credentials, local data, connect at launch, and music-source terms. |
| [`history/README.md`](history/README.md) | The port's phases and lanes, and the historical records below. |

## Project site

| Document | What it covers |
|---|---|
| [`site/index.html`](../site/index.html) | The public landing page, deployed to <https://vkieling.github.io/huabridge/> by `.github/workflows/pages.yml`. |

## Connection, protocol and simulator

| Document | What it covers |
|---|---|
| [`fit4-connection-flow.md`](fit4-connection-flow.md) | The Fit 4's observed discover → pair → authenticate → account sequence, its quirks versus the reference client, and the credential lifecycle. |
| [`helper-protocol.md`](helper-protocol.md) | The NDJSON protocol spoken by the macOS Bluetooth helper and by `huabridge-sim-helper`. |
| [`linux.md`](linux.md) | The Linux BlueZ/RFCOMM transport: design, dependency, channel resolution, error mapping and the hardware verification still owed (status: unverified). |
| [`sim.md`](sim.md) | The virtual watch: scenarios, dataset, replay files and what it deliberately does not implement. |
| [`debugging.md`](debugging.md) | Diagnostic tools (`diagnose`, trace, PacketLogger, `bluetoothd` logs) and how each failure stage presents. |
| [`evidence.md`](evidence.md) | The one read-only evidence run for stress v3584, recent sleep and the `1a/05` reply: exact command, bundle fields and privacy rules. |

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
| [`devices/adding-a-model.md`](devices/adding-a-model.md) | Adding a watch model: `diagnose --report --draft`, the registry row, quirks and an optional simulator model. |
| [`devices/verification.md`](devices/verification.md) | The runbook for promoting one registry row from untested to verified: authorization, report, trace rules, per-area reads and evidence. |

## Desktop app

| Document | What it covers |
|---|---|
| [`desktop-music.md`](desktop-music.md) | The Music screen and transfer queue: source registry, Pocket Casts, YouTube & Music, Spotify, Apple Music, watch limits, and the live verification procedure. |
| [`desktop.md`](desktop.md) | Cross-screen desktop behaviour: colour, link drag and drop, route map tiles, startup restore, sync selection and incremental sync. |

## Releasing

| Document | What it covers |
|---|---|
| [`releasing.md`](releasing.md) | Versioning, tagging `vX.Y.Z`, the draft release workflow, and signed-release requirements. |

## History

| Document | What it covers |
|---|---|
| [`history/README.md`](history/README.md) | How the project was ported to Rust, and the phase records. |
| [`history/investigation-2026-11.md`](history/investigation-2026-11.md) | Chronological record of how SDP and pairing were debugged, and why each guard or workaround exists. |

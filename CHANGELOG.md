# Changelog

All notable changes to this project are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it has public releases.

## [0.1.0] - Unreleased

The first public release, source only. It is a research-grade release: the Watch Fit 4 and the
Honor MagicWatch 2 are verified on real hardware, the Watch Fit 3, Fit 4 Pro, Fit 5, Fit 5 Pro and
Watch GT 2 (Pro) are experimental and need an explicit acknowledgement before any write, and all other registry rows stay read-only.

### Added

- A sans-IO Rust protocol stack (`huabridge-proto`): CRC and framing, TLV, command policy,
  redacted tracing, Huawei/HiChain authentication and crypto, and codecs and parsers for the
  supported data areas.
- A device registry (`huabridge-devices`) with transport, authentication hints, quirks and
  support tiers; the Watch Fit 4 and the Honor MagicWatch 2 are verified, and the Watch Fit 3/4 Pro/5/5 Pro
  and GT 2 (Pro) are experimental.
- An async session layer (`huabridge-session`) covering discovery, connect, pairing, capability
  discovery, account submission and per-area readers, plus a file-based credential lifecycle.
- A SQLite store (`huabridge-store`) with JSON export and the Swift-compatible credential file.
- A virtual Watch Fit 4 and Honor MagicWatch 2 simulator (`huabridge-sim`) for offline development
  and tests, with replayable scenarios.
- The `huabridge-cli` CLI: `doctor`, `account`, `credentials`, `devices`, `scan`, `services`,
  `probe`, `diagnose`, `pair`, `fetch`, `music upload|delete` and `watchfaces activate|delete`,
  with a `--sim` switch and a non-zero or partial-failure exit status for scripted use.
- Read-only data areas: capabilities, device information, activity, sleep, workouts (including
  VO₂max), alarms, watchfaces, apps, music, contacts, raw files (TruSleep, stress, ECG,
  GPS/PDR) and the P2P dictionary (skin temperature, HRV, emotion, sleep apnea).
- A Tauri 2 desktop app with a React UI: today/trends/day detail, sleep and workouts with route
  maps, device and sync screens, diagnostics, watchface management, and music transfer.
- Durable per-source read status for basic sleep, detailed sleep and stress, kept apart from sync
  coverage: not synced, successfully empty for the window, old-only records, unsupported by the
  watch, unrecognized file format, and failed reads stay distinct, and Diagnostics shows each
  source's last successful read. Stale and partial payloads never advance the source's covered
  window; stress completeness is carried as complete, incomplete or unknown from the actual
  download length and a credible declared size, and old-sync files aggregate the same evidence
  conservatively.
- Desktop music sources: local files, Apple Music links, public Spotify playlists through the
  user's own `spotdl`, and YouTube/YouTube Music through the user's own `yt-dlp` and `ffmpeg`.
- A macOS Bluetooth Classic helper (`HuaBridgeMacBT` and the `HuaBridgeBTHelper` NDJSON process),
  bundled with the CLI and desktop app so macOS grants Bluetooth access.
- An About screen and `huabridge-cli --version` with the licence, source location and
  non-affiliation notice; `NOTICE.md`, `THIRD_PARTY_NOTICES.md` and `LICENSES/` ship in both
  bundles.
- Contributor, security and conduct documents, issue and pull-request templates, Dependabot,
  CodeQL and `cargo-deny` checks.

### Changed

- The project is named HuaBridge (`huabridge-*` crates, the `huabridge-cli` CLI,
  `~/.config/huabridge`, `HUABRIDGE_*` environment variables). Data and settings from the
  pre-rename locations and variable names are copied over once on first run; the originals are
  left in place.
- The startup check of a remembered watch defaults on for the first remembered watch; a saved off
  setting is preserved.
- Desktop route maps load OpenStreetMap tiles by default; an explicit off choice in App settings or
  the route panel still keeps them off, and opening a route map contacts the configured tile host
  with the visible map area.
- `--no-submit-account` is the only connection diagnostics switch; the former environment
  switches and experiment flags are gone.
- Music uploads write one `28/05` round's `28/06` frames in a single transport write
  (`HUABRIDGE_UPLOAD_BATCH=0` restores the old path), read the `25/04`/`25/05` pre-upload check on
  the upload connection instead of a second one, skip the post-completion metadata wait when the
  watch already asked during the transfer and otherwise wait 3 s
  (`HUABRIDGE_UPLOAD_METADATA_WAIT_MS`), and scale the overall deadline with the file size. The
  macOS helper's RFCOMM fragment window stays at 1 unless `HUABRIDGE_HELPER_WRITE_WINDOW` sets
  2–4 for an A/B.
- Documentation for the protocol, data layouts, the Fit 4 connection flow, debugging, the
  simulator, the desktop app and the device-verification runbook.

### Security

- Credentials are stored only in a `0600` file; account IDs, addresses, keys and health values are
  kept out of logs and are redacted in trace output.
- Commands that change watch state are explicit, never retried automatically, and gated by the
  policy module and support tier.
- The desktop app opens external links in the browser, caps
  remote responses and uploads, refuses downloads from local-network addresses, and ships
  without source maps.

[0.1.0]: https://github.com/vkieling/huabridge/releases/tag/v0.1.0

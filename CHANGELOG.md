# Changelog

All notable changes to this project are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it has public releases.

## [Unreleased]

### Added

- Initial open-source preparation: `NOTICE.md`, `THIRD_PARTY_NOTICES.md`, `LICENSES/`, community
  and security documents, issue and pull-request templates, and Dependabot configuration.

### Changed

- Project and crate names move to HuaBridge (`huabridge-*` crates, `huabridge-fit` CLI,
  `~/.config/huabridge`, `HUABRIDGE_*` environment variables, and the Swift `HuaBridgeBTHelper`
  and `HuaBridgeMacBT` helper modules).

## [0.1.0] - 2026-11-28

The first tagged state of the repository. It is a research-grade release: the Watch Fit 4 is the
only verified model, all other registry rows stay read-only, and experimental models require an
explicit acknowledgement before any write.

### Added

- A sans-IO Rust protocol stack (`huabridge-proto`): CRC and framing, TLV, command policy,
  redacted tracing, Huawei/HiChain authentication and crypto, and codecs and parsers for the
  supported data areas.
- A device registry (`huabridge-devices`) with transport, authentication hints, quirks and
  support tiers; the Watch Fit 4 is verified and the Watch Fit 3/4 Pro/5/5 Pro are experimental.
- An async session layer (`huabridge-session`) covering discovery, connect, pairing, capability
  discovery, account submission and per-area readers, plus a file-based credential lifecycle.
- A SQLite store (`huabridge-store`) with JSON export and the Swift-compatible credential file.
- A virtual Watch Fit 4 and Honor MagicWatch 2 simulator (`huabridge-sim`) for offline development
  and tests, with replayable scenarios.
- The `huabridge-fit` CLI: `doctor`, `account`, `credentials`, `devices`, `scan`, `services`,
  `probe`, `diagnose`, `pair`, `fetch`, `music upload|delete` and `watchfaces activate|delete`,
  with a `--sim` switch and a non-zero or partial-failure exit status for scripted use.
- Read-only data areas: capabilities, device information, activity, sleep, workouts (including
  VO₂max), alarms, watchfaces, apps, music, contacts, raw files (TruSleep, stress, ECG,
  GPS/PDR) and the P2P dictionary (skin temperature, HRV, emotion, sleep apnea).
- A Tauri 2 desktop app with a React UI: today/trends/day detail, sleep and workouts with route
  maps, device and sync screens, diagnostics, watchface management, and music transfer.
- Desktop music sources: local files, Apple Music links, public Spotify playlists through the
  user's own `spotdl`, and YouTube/YouTube Music through the user's own `yt-dlp` and `ffmpeg`.
- A macOS Bluetooth Classic helper (`HuaweiWatchMacBT` and the `HuaweiBTHelper` NDJSON process),
  bundled with the CLI and desktop app so macOS grants Bluetooth access.
- Documentation for the protocol, data layouts, the Fit 4 connection flow, debugging, the
  simulator, the desktop app and the device-verification runbook.

### Security

- Credentials are stored only in a `0600` file; account IDs, addresses, keys and health values are
  kept out of logs and are redacted in trace output.
- Commands that change watch state are explicit, never retried automatically, and gated by the
  policy module and support tier.

[Unreleased]: https://github.com/vkieling/huabridge/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/vkieling/huabridge/releases/tag/v0.1.0

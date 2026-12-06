# Privacy and local data

HuaBridge is local-first. Health data never leaves the machine, there is no telemetry or account
sync, and nothing runs in the background. The watch is reached over local Bluetooth only. This page
lists every exception, every file the app keeps, and the terms that apply to the optional music
sources.

## What goes over the network

The desktop app's outbound requests are limited to features you opt into:

- The public provider link, playlist metadata, search terms and media IDs you ask it to resolve are
  sent to YouTube/YouTube Music, Spotify, Apple Music or Pocket Casts respectively, and a download
  fetches the media from the provider or publisher it names.
- Workout-map tiles are on by default and go to the configured tile server (OpenStreetMap by
  default) when a route map opens, for the visible map area and zoom level. The GPS track itself is
  never uploaded. Turn tiles off in App settings to stop the request.
- Nothing else. There is no telemetry, account sync or background service.

The CLI never contacts a provider. Live reads go to the watch over Bluetooth; the simulator is
entirely in-process.

## Credentials and local data

The Huawei account ID, watch credentials and the remembered watch live in `~/.config/huabridge/`:
`credentials.json`, `account.json` and `startup.json` are mode 0600 in a 0700 directory. The desktop
data tree (SQLite store, raw files, downloads and the music library) lives under the platform data
directory. Nothing in that local tree is uploaded.

Read the account ID with `huabridge-cli account status`; it prints a masked value. Never print or
commit `credentials.json` or `account.json`.

## Connect at launch

The app remembers the last live watch that completed a pairing or an authenticated read. At launch
it can make **one** authenticated check (`Intent::Fetch(Device)`) of that watch: it submits the
account, discovers capabilities and closes the link. It never pairs, reads an area or keeps a
socket. Connect at launch is **opt-in for newly remembered watches**; turn it on in App settings if
you want the check. A manual recovery button can always run one check, and a failed check leaves the
saved pairing, the last sync and every cached screen in place. See
[`desktop.md`](desktop.md#startup-restore-and-the-one-check).

## Music sources and provider terms

The music features are opt-in, use tools you supply, and are not a download service. Depending on
where you live and on the provider's terms, downloading or converting a stream may be prohibited or
may require a subscription; check the provider's terms and your local law before using those tabs.
HuaBridge bundles no audio, bypasses no DRM and does not support subscription-protected playback:
Apple Music subscription audio is out of scope, and YouTube/Spotify downloads only work when the
public source is already accessible to your tools. The providers' own terms also apply to the
metadata the desktop sends.

The desktop app never bundles, downloads or auto-installs those tools; it runs your copies and
reports a missing or unusable tool in the panel.

## Live-watch safety

The watch is a real, personal device that is also paired with a phone and Huawei Health. Sync it
with Huawei Health first, accept the on-watch pairing confirmation, and decline any reset, restore or
phone-transfer prompt. Only one live attempt per change is supported: read the trace, fix the code
offline, then try again. Re-enable phone Bluetooth after a live run and confirm Huawei Health still
reconnects.

The live-watch and privacy rules for contributors are in [`../CONTRIBUTING.md`](../CONTRIBUTING.md).

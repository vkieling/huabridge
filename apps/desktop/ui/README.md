# HuaBridge desktop UI

The Tauri app's webview UI: React 19, TypeScript (strict), Vite, Tailwind 4, TanStack Query, React
Router, uPlot for dense series, MapLibre for routes, and Radix Dialog for the phone navigation, the
sync sheet and the sync-area menu.

Every screen runs on `src/data/source.ts`'s `DataSource` interface. `src/data/mock.ts` is the
offline implementation (`src/data/index.ts` is the one selection point); the Tauri-backed
implementation plugs in behind the same interface without touching a screen. View models live in `src/data/types.ts`;
they are display types (kcal, metres, seconds, bpm, percent), not the Rust structs.

## Screens

| Screen | Route |
| --- | --- |
| Today | `#/`, `#/?date=YYYY-MM-DD` |
| Trends | `#/trends`, `#/trends/:metric?range=week\|month\|year` |
| Sleep | `#/sleep`, `#/sleep/:date` |
| Workouts | `#/workouts` |
| One workout | `#/workouts/:id` |
| Device | `#/device` |
| Watchfaces | `#/watchfaces` |
| Watch settings | `#/settings` |
| App settings | `#/app-settings`, `#/app-settings#maps`, `#/app-settings?account=change` |
| Huawei account help | `#/help/huawei-account` |
| Diagnostics | `#/diagnostics` |
| Connect flow | `#/connect` |

`HashRouter` keeps the built app working when it is opened from `dist/index.html` and inside the
Tauri asset protocol.

Today's date is URL state: the undated route is today, and `#/?date=YYYY-MM-DD` opens a past day
with its own totals, sleep, workouts and seven-day chart. The date must be a real local calendar
day and not in the future; an invalid or future value falls back to today with a notice. The
controls use ordinary links and history entries, so browser back/forward walks the days and the
sidebar's Today link resets to the undated route. Every read is local; opening a date never syncs.

Today, Trends and Workouts key their reads by the shell's device/store scope. A watch or demo
switch starts in a fresh query namespace, so the previous watch's cached day or workout list is not
shown while the new read is pending; the existing post-sync refresh still invalidates every scoped
key.

## Mock flags

The mock is deterministic (fixed "now": Sunday 22 November 2026, 16:38 +01:00) and simulates
latency and a per-area sync. Three flags make every state reviewable without touching code:

- `?mock=empty` — zero or missing readings everywhere, empty tables, empty charts;
- `?mock=error` — every read rejects with a helper-timeout message;
- `?mock=loading` — requests never settle, so the layout keeps its skeleton;
- `?mock=slow` — normal data at a slow cadence (for reading the sync sheet);
- `?mock=zero` — a recorded zero-step day (`0` steps/kcal/metres with their presence flags set),
  for checking that a measured zero is not shown as missing.

`?theme=dark` or `?theme=light` overrides the stored theme for one load, for screenshots. Both flags
go before the hash: `index.html?mock=empty&theme=dark#/sleep`.

`?music=stale` moves the mock clock twenty minutes past its fixed `readAt`, so the Music screen's
automatic background read and inline *Refreshing from watch…* status can be inspected without a
watch. Combine it with `?mock=slow` to hold the state long enough for a screenshot.

`?account=none` makes the mock start without a configured Huawei account (the default mock has one
set in the app), for the Connect warning and App settings empty state. The change dialog is also
URL state: `#/app-settings?account=change` opens it.

## Privacy and map tiles

Fonts are bundled from `@fontsource`. The route map is on by default and uses OpenStreetMap, so
opening a workout's map sends the visible map area and zoom level to the configured tile provider;
the GPS track itself is never uploaded. App settings and the route panel can turn tiles off, and an
explicit off choice is remembered even though the default is on. A person who turned tiles off sees
a warning before tiles are loaded again. That tile request is the only outbound network call this UI
makes; the watch and its readings never leave the app.

## Checks

```sh
npm run build   # tsc --noEmit + vite build
npm run lint
npm test        # vitest: range aggregation, HR zones, splits, stage mapping, sync progress
```

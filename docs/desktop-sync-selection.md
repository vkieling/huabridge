# Desktop sync selection

The top bar's **Sync now** is a split control: the main button reads the user's saved selection and
the chevron opens the area menu. This page records what the selection means, how it is stored, and
which decisions are deliberate.

## Areas

| Area | Default | Feeds |
|---|---|---|
| `device` | on | Device identity, battery; also refreshes the capability map |
| `activity` | on | Today, Trends |
| `sleep` | on | Sleep night list, stages and score |
| `workouts` | on | Workouts list, samples and maps |
| `music` | on | Music library and upload checks |
| `files` | on | Sleep detail (TruSleep dictionary), workout GPS routes |
| `alarms` | off | Watch settings: alarm times |
| `watchfaces` | off | Watchfaces screen: installed faces, names and flags; Watch settings count |
| `apps` | off | Watch settings: installed apps |

`p2p` is deliberately absent. It returns the data dictionary (temperature, HRV, emotion, apnea),
but no desktop screen renders those fields, so offering it would only add a connection. `contacts`
is not a selectable UI area either; Watch settings shows its capacity from the same reads it already
has.

The six standard areas are the old `DEFAULT_SYNC_AREAS`. The three Watch settings areas are real
watch reads that the default run never requested, so they stay opt-in rather than silently making
every sync longer. Device's description says "Device also refreshes the capability list" because
the capability map is captured from the device session (`FetchOptions::capture_capabilities`); no
other area refreshes it. Deselecting Device leaves the map as of the last read.

## Persistence

`apps/desktop/ui/src/lib/sync-selection.ts` owns the model.

- Key: `fit-reader.sync-selection.v1`, value `{"version":1,"areas":["device",…]}`.
- Validated on every read: unknown ids are dropped, duplicates and order are normalized to the
  menu's order, and unreadable JSON, a foreign version or an empty list fall back to all six
  standard areas. The menu also refuses to clear the last selected checkbox, so an empty run cannot
  be created through the UI.
- Checkbox changes are the saved default immediately. The menu has **Sync selected** (start a run
  now) and **Reset to default**; there is no separate save step to forget.
- The choice is per Mac, not per watch; a watch with less capability simply skips an area through
  its normal capability gate.

## Behaviour

- **Main button.** Runs the saved selection. It keeps the plain `Sync now` word for the untouched
  default and otherwise shows the count (`Sync now · 4 of 6`, `Sync now · 6 of 6 + 1`, or
  `Sync now · all areas`). A small dot on the chevron marks a non-default selection when the narrow
  layout hides the label. The accessible name names every selected area.
- **Menu.** A Radix dialog, because the project has no popover dependency and the dialog already
  gives focus trapping, Escape, and a responsive width. It groups the standard areas and the Watch
  settings extras, states that files reads routes and detailed sleep, and notes that Device also
  refreshes capabilities. No estimate is shown: the live area times are not stable enough to
  promise a duration.
- **Busy.** Both halves are disabled while a sync, a music upload or a music delete owns the watch,
  with the same sentences as before (and the label becomes Syncing / Uploading / Deleting). The
  selection cannot be edited mid-operation.
- **Background runs.** `openSync(areas, { background: true })` runs the same sync without the
  progress dialog, for automatic reads that must not cover their screen. It keeps the one-operation
  lock, progress events, history, final refresh and the top bar's pill and Cancel control; omitting
  the option keeps every existing caller's dialog behaviour.
- **Scoped syncs are unchanged.** `openSync(["music"])`, Sleep's `Sync files`, Workouts'
  `Sync workouts`, Device's `Sync the device area` and Connect's first sync pass an explicit list;
  `resolveSyncAreas` returns that list and never the saved selection. Connect's first sync stays
  all six standard areas, not the user's narrowed default, so a fresh pairing still completes the
  picture.
- **Counts.** `SyncDialog` and `syncRunSummary` count `run.areas`, which the Rust app builds from
  the requested list, so a scoped run says `2 of 3 read`, never `2 of 6`.
- **Excluded areas in screens.** Sleep, Workouts and Device use the saved selection to change an
  empty state from "not synced" to "not in your sync selection"; their sync buttons remain scoped
  and read the area once. Music's not-read copy no longer promises that the ordinary sync reads
  music when the selection leaves it out.

## Backend

No Rust change is needed: `start_sync` already validates the requested area names, builds its
per-area report from them and treats an empty list as `Area::ALL` (the UI never sends one). The
capability capture stays tied to the device area.

## Tests

- `lib/sync-selection.test.ts`: default six, unreadable/empty/unknown/duplicate storage, the
  last-area guard, explicit-list bypass, button labels and accessible names.
- `components/SyncMenu.test.tsx`: checkboxes and descriptions, the last-area disabled state,
  Select all, partial count and marker, disabled states with their accessible reason.
- `components/AppShell.test.tsx`: the shell renders the saved selection on the button, and a plain
  `openSync` request carries the saved areas.
- `components/AppShell.background-sync.test.tsx`: a background run opens no dialog, still sets the
  busy flags and top-bar pill, stays cancellable from the top bar and keeps the one-operation lock;
  a normal `openSync` still opens the dialog.
- `components/SyncDialog.test.tsx`: a partial run with three requested areas says `2 of 3 read`.
- `screens/Sleep.test.tsx`, `screens/Workouts.test.tsx`: excluded-area copy.

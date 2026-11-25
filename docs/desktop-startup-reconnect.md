# Startup restore and the one check

The desktop app remembers the last **live** watch that completed a pairing or authenticated a read.
It is not the store's `devices.last_seen`: that field also changes for a device listing, a
selection or a run whose connection never authenticated.

## What is stored

`~/.config/huawei-fit/startup.json`, beside `credentials.json`, mode 0600 in a 0700 directory:

| Field | Meaning |
|---|---|
| `watch.address` | the remembered live address (local only, never printed) |
| `watch.name` | the safe display name captured at success |
| `watch.lastAuthenticatedAt` | when the watch last accepted this Mac's credential |
| `checkOnOpen` | the user's setting; on by default for the first remembered watch |

Only a successful `pair`, a successful authenticated read, an upload completion or a successful
startup check writes the file. A failed attempt leaves the previous record untouched. Demo mode
never reads or writes this file.

## What happens on launch

1. The record is loaded and its watch is selected **before** any Bluetooth helper starts. Identity,
   saved pairing, last-sync history and cached area documents all come from local files, so the
   screens render while the watch is out of range.
2. With the setting on, and only for a watch whose saved credential is still `paired`, the app makes
   **one** `Intent::Fetch(Device)` connection. It submits the account, discovers capabilities,
   closes, and is never retried. It does not bind, pair, read an area, change trust or keep a socket.
3. A successful check records the watch again and ends `ready` with the link closed. The shell says
   **Ready**, never **Connected**.
4. An unanswered watch, a missing credential, a rejected credential or another failure keeps the
   saved pairing, the last sync and every cached screen. The shell offers an explicit retry (for an
   unanswered/failed check) or the Connect screen (for a missing/rejected credential).

The startup check uses the same single watch-operation slot as a sync, upload, delete or pairing.
A manual operation that already owns the watch makes the check a no-op; the shell disables manual
watch controls while the one check runs. A result is discarded if the selected watch changed or a
new watch was remembered while it was in flight.

## Setting

App settings → **Startup** controls `checkOnOpen`. It is on by default for a remembered watch and
can be turned off. The explicit recovery button still runs one manual check even when the automatic
setting is off.

## Tests

`apps/desktop/src-tauri/src/startup.rs` covers a restart with no Bluetooth, `last_seen` not being
evidence, multiple watches, an explicit off setting, missing credentials, operation-guard exclusion,
failure classification and a stale-result fence. `apps/desktop/ui/src/lib/startup.test.ts` and the
App settings tests cover the Ready/not-Connected words, recovery actions and the switch.

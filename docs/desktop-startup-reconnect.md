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
| `checkOnOpen` | the user's setting; off by default for a newly remembered watch and preserved once saved |

Only a successful `pair`, a successful authenticated read, an upload completion or a successful
startup check writes the file. A failed attempt leaves the previous record untouched. Demo mode
never reads or writes this file. The temporary is created mode 0600 from its first byte, and a
failed rename removes it.

## What happens on launch

1. The record is loaded and its watch is selected **before** any Bluetooth helper starts. Identity,
   saved pairing, last-sync history and cached area documents all come from local files, so the
   screens render while the watch is out of range.
2. When no record exists yet (an older CLI or desktop pairing), a single unambiguous watch is
   restored locally, without Bluetooth discovery:
   - exactly one `persistent-auth-credential` for the configured account is used; or
   - when there is no persistent credential at all, exactly one desktop cache with a successful
     local read is restored offline.
   Zero or multiple candidates select nothing. A credential whose fingerprint belongs to another
   account is not used. `devices.last_seen` is never evidence on its own.
3. An inferred watch is not written to `startup.json`; the next successful pairing or authenticated
   read makes it explicit. A history-only restore has `automaticCheck: false`, so it stays offline
   and never starts an inferred background check. An explicit off setting is preserved.
4. With the setting on, and only for a watch whose saved credential is still `paired`, the app makes
   **one** `Intent::Fetch(Device)` connection. It submits the account, discovers capabilities,
   closes, and is never retried. It does not bind, pair, read an area, change trust or keep a socket.
5. A successful check records the watch again and ends `ready` with the link closed. The shell says
   **Ready**, never **Connected**.
6. An unanswered watch, a missing credential, a rejected credential or another failure keeps the
   saved pairing, the last sync and every cached screen. The shell says **Offline** for an
   unanswered/failed check and offers an explicit retry, or the Connect screen for a missing/rejected
   credential.

The startup check uses the same single watch-operation slot as a sync, upload, delete or pairing.
A manual operation that already owns the watch makes the check a no-op; the shell disables manual
watch controls while the one check runs. The stale-result fence and the marker/link mutation happen
under one state lock (`complete_startup_success` / `complete_startup_failure`), so a selection change
or newer pairing cannot land between the check and the write. The shell decides the automatic check
once per launch; toggling the setting afterwards neither re-runs it nor resets the current phase.

## Setting

App settings → **Startup** controls `checkOnOpen`. It is off by default for a newly remembered
watch, so the automatic check is an explicit opt-in; a value the user already saved is kept. The
explicit recovery button still runs one manual check even when the automatic setting is off.

## Tests

`apps/desktop/src-tauri/src/startup.rs` covers a restart with no Bluetooth, the zero/one/multiple
credential fallback, reliable-history fallback, account mismatch, `last_seen` not being evidence,
preserving an explicit off setting, phase-preserving toggles, missing credentials, operation-guard
exclusion, failure classification, private temporaries and the atomic stale-result fence.
`apps/desktop/ui/src/lib/startup.test.ts` and the App settings tests cover the Ready/Offline words,
recovery actions and the switch.

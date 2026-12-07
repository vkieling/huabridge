//! Command policy: which service/command pairs an intent may send or accept.
//!
//! The tables are allow-lists built from the real-watch flow in
//! `docs/fit4-connection-flow.md`, the per-area byte layouts in `docs/data/*.md` and the
//! documented request shapes. Anything not listed is refused, so settings, sync, reset, account
//! switch, OTA, uploads and live measurements can never be sent by accident. Time is refused too,
//! except the single `01/05` set-time a legacy `pair` sends (user-approved, see
//! [`PAIR_SET_TIME`]). Every row cites its source.

use std::fmt;

/// One allowed direction of one service/command pair, with the document that justifies it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PolicyRow {
    /// Service identifier.
    pub service: u8,
    /// Command identifier.
    pub command: u8,
    /// Direction the row permits.
    pub direction: Direction,
    /// Documentation section that justifies the row.
    pub source: &'static str,
}

/// Direction of a message on the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Sent by this host to the watch.
    HostToWatch,
    /// Sent by the watch to this host.
    WatchToHost,
}

/// Data area a `Fetch` intent reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Area {
    /// `01/02`, `01/03`, `01/37` capability discovery.
    Capabilities,
    /// Product info, battery, sync flags, wear/connect status (`01`).
    Device,
    /// Daily totals and per-minute activity (`07`).
    Activity,
    /// Basic sleep periods (`07`).
    Sleep,
    /// Workout summaries, samples, pace, SpO₂, sections (`17`).
    Workouts,
    /// Event and smart alarms (`08`).
    Alarms,
    /// Watchface parameters, list and names (`27`).
    Watchfaces,
    /// App parameters and list (`2A`).
    Apps,
    /// Stored tracks and playlists (`25`).
    Music,
    /// Contact capacity (`03`).
    Contacts,
    /// File downloads over `2C` and `0A`.
    Files,
    /// P2P data dictionary (`34`).
    P2p,
}

impl Area {
    /// Every area, in the CLI's `fetch` order.
    pub const ALL: [Area; 12] = [
        Area::Capabilities,
        Area::Device,
        Area::Activity,
        Area::Sleep,
        Area::Workouts,
        Area::Alarms,
        Area::Watchfaces,
        Area::Apps,
        Area::Music,
        Area::Contacts,
        Area::Files,
        Area::P2p,
    ];

    /// CLI name of the area.
    pub fn name(self) -> &'static str {
        match self {
            Area::Capabilities => "capabilities",
            Area::Device => "device",
            Area::Activity => "activity",
            Area::Sleep => "sleep",
            Area::Workouts => "workouts",
            Area::Alarms => "alarms",
            Area::Watchfaces => "watchfaces",
            Area::Apps => "apps",
            Area::Music => "music",
            Area::Contacts => "contacts",
            Area::Files => "files",
            Area::P2p => "p2p",
        }
    }

    /// Parses a CLI area name.
    pub fn from_name(name: &str) -> Option<Area> {
        Area::ALL.into_iter().find(|area| area.name() == name)
    }
}

/// What the caller is about to do with the watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Intent {
    /// One plaintext link-parameters query, no authentication (`probe`).
    Probe,
    /// Local state only; never opens RFCOMM (`diagnose`).
    Diagnose,
    /// Authenticate, bind or reconnect, and submit the account id (`pair`).
    Pair,
    /// Authenticate with a stored credential and read one area (`fetch`).
    Fetch(Area),
    /// Authenticate with a stored credential and upload one music file (`upload-music`).
    ///
    /// Its rows are exactly the commands a music upload sends: file info, hash, consult ack,
    /// chunks, completion and the metadata exchange, plus the `25/04`/`25/05` pre-upload check the
    /// CLI now reads on the upload connection instead of opening a second one; see
    /// `docs/data/music-upload.md`.
    UploadMusic,
    /// Authenticate with a stored credential and delete watch playlists and songs
    /// (`delete-music`).
    ///
    /// Its rows are exactly `25/08` in both directions, the `MusicOperation` command (only the
    /// delete operations `1` and `4`). It never sends a read or another write; see
    /// `docs/data/other.md`, "Music operations".
    MusicManage,
    /// Authenticate with a stored credential and change one existing event alarm (`08/01`).
    ///
    /// Its rows are the fresh `08/03` read and the post-write `08/03` readback, plus `08/01` in
    /// both directions. The reference client's `Alarms.EventAlarmsRequest` replaces the whole
    /// event-alarm list, so the intent needs the read even though only one item changes. The
    /// smart-alarm commands `08/02`/`08/04` stay out; see `docs/data/other.md`, "Alarms".
    AlarmManage,
    /// Authenticate with a stored credential and activate or delete one installed watchface
    /// (`watchfaces activate|delete`).
    ///
    /// Its rows are the `27/01`, `27/02` and `27/06` reads (the current list and its names, before
    /// and after the operation) plus `27/03` in both directions. `27/03` is allowed only for this
    /// intent, and only with an operation value [`WATCHFACE_OPERATIONS`] names
    /// (`Watchface.WatchfaceOperation.operationActive`/`operationDelete`); every other intent and
    /// value is refused. The `28` upload and `27/05` confirmation stay out. See
    /// `docs/data/watchfaces.md` §1.5 and "Phase 3".
    WatchfaceManage,
}

/// Watch-initiated pushes that arrive between requests and which this host skips instead of
/// failing the session.
///
pub const IGNORABLE_UNSOLICITED: [[u8; 2]; 4] = [
    // 0x01/0x3D WearStatus, pushed right after the HiChain bind completes.
    [0x01, 0x3d],
    // 0x37/0x04 DataSync DictDataCommand, pushed right after 0x1A/0x05.
    [0x37, 0x04],
    // 0x37/0x01 DataSync config push, sent periodically by the Fit 4 during fetch and upload
    // (docs/data/fit4-observed.md quirk 13). Receiving it never makes the host send anything.
    [0x37, 0x01],
    // 0x37/0x02 DataSync event push. The Fit 4 sends it unprompted on ordinary connections
    // (2026-11-29, during the upload capability read); it is only ever skipped, never answered.
    [0x37, 0x02],
];

/// Const constructor for policy rows.
const fn row(service: u8, command: u8, direction: Direction, source: &'static str) -> PolicyRow {
    PolicyRow {
        service,
        command,
        direction,
        source,
    }
}

const HOST: Direction = Direction::HostToWatch;
const WATCH: Direction = Direction::WatchToHost;

/// Link parameters and authentication, reconnect path.
/// Source: `docs/fit4-connection-flow.md` steps 1–3 and 6.
const AUTH_RECONNECT: &[PolicyRow] = &[
    row(0x01, 0x01, HOST, "docs/fit4-connection-flow.md step 1"),
    row(0x01, 0x16, HOST, "docs/fit4-connection-flow.md step 2"),
    row(0x01, 0x33, HOST, "docs/fit4-connection-flow.md step 3"),
    row(0x01, 0x28, HOST, "docs/fit4-connection-flow.md step 6"),
    row(0x01, 0x13, HOST, "docs/fit4-connection-flow.md legacy auth"),
    row(
        0x01,
        0x01,
        WATCH,
        "docs/fit4-connection-flow.md step 1 reply",
    ),
    row(
        0x01,
        0x16,
        WATCH,
        "docs/fit4-connection-flow.md step 2 reply",
    ),
    row(
        0x01,
        0x33,
        WATCH,
        "docs/fit4-connection-flow.md step 3 reply",
    ),
    row(
        0x01,
        0x28,
        WATCH,
        "docs/fit4-connection-flow.md steps 5–6 replies",
    ),
    row(
        0x01,
        0x13,
        WATCH,
        "docs/fit4-connection-flow.md legacy reply",
    ),
];

/// PIN code and legacy bond exchanges; first bind and resume bind only.
/// Source: `docs/fit4-connection-flow.md` steps 4–5, 6.
const AUTH_BIND: &[PolicyRow] = &[
    row(0x01, 0x2c, HOST, "docs/fit4-connection-flow.md step 4"),
    row(
        0x01,
        0x0e,
        HOST,
        "docs/fit4-connection-flow.md step 5/6 bond",
    ),
    row(
        0x01,
        0x0f,
        HOST,
        "docs/fit4-connection-flow.md step 5/6 bond parameters",
    ),
    row(0x01, 0x2c, WATCH, "docs/fit4-connection-flow.md step 4"),
    row(
        0x01,
        0x0e,
        WATCH,
        "docs/fit4-connection-flow.md step 5/6 bond reply",
    ),
    row(
        0x01,
        0x0f,
        WATCH,
        "docs/fit4-connection-flow.md step 5/6 bond parameters reply",
    ),
];

/// Capability discovery, sent before the account command and before every read.
/// Source: `docs/data/capabilities.md`.
const CAPABILITIES: &[PolicyRow] = &[
    row(
        0x01,
        0x02,
        HOST,
        "docs/data/capabilities.md 1. Supported services",
    ),
    row(
        0x01,
        0x03,
        HOST,
        "docs/data/capabilities.md 2. Supported commands",
    ),
    row(
        0x01,
        0x37,
        HOST,
        "docs/data/capabilities.md 3. Expanded capabilities",
    ),
    row(0x01, 0x02, WATCH, "docs/data/capabilities.md 1. reply"),
    row(0x01, 0x03, WATCH, "docs/data/capabilities.md 2. reply"),
    row(0x01, 0x37, WATCH, "docs/data/capabilities.md 3. reply"),
];

/// Account submission, sent by every authenticated intent.
/// Source: `docs/fit4-connection-flow.md` step 8 and "Account submission on every connection".
///
/// Every authenticated connection submits the account id. The Fit 4 ended a connection about
/// 26 s after it opened until this host sent it too (`docs/data/fit4-observed.md` quirk 8), so
/// `pair`, `fetch` and `upload-music` all carry the row. It is the account **submission**, not the
/// switch: `1a/01`–`1a/04` and `1a/06` stay on [`DENIED`].
const ACCOUNT: &[PolicyRow] = &[
    row(0x1a, 0x05, HOST, "docs/fit4-connection-flow.md step 8"),
    row(0x1a, 0x05, WATCH, "docs/fit4-connection-flow.md step 8"),
];

/// The one `01/05` set-time a legacy `pair` sends.
///
/// Source: user-approved exception (2026-12-08). The reference client's normal mode
/// (`initializeDeviceConfigure`) sets the time once after authentication; a Bluetooth Classic
/// watch on the legacy path stays on its "open Huawei Health" setup screen until it receives one.
/// The reference client does not bond a Classic device, so this replaces the bond the simulator
/// used to run. Every other intent keeps `01/05` on [`DENIED`]; the watch's reply is listed so the
/// exchange can complete.
const PAIR_SET_TIME: &[PolicyRow] = &[
    row(
        0x01,
        0x05,
        HOST,
        "user-approved exception: legacy pair sets time once, reference client initializeDeviceConfigure",
    ),
    row(
        0x01,
        0x05,
        WATCH,
        "user-approved exception: legacy pair set-time reply",
    ),
];

/// Pushes that are always skippable, in either intent.
/// Source: `docs/fit4-connection-flow.md` "Unsolicited pushes".
const PUSHES: &[PolicyRow] = &[
    row(
        0x01,
        0x3d,
        WATCH,
        "docs/fit4-connection-flow.md unsolicited pushes",
    ),
    row(
        0x37,
        0x04,
        WATCH,
        "docs/fit4-connection-flow.md unsolicited pushes",
    ),
    row(
        0x0f,
        0x04,
        WATCH,
        "docs/fit4-connection-flow.md unsolicited pushes",
    ),
    row(0x37, 0x01, WATCH, "docs/data/fit4-observed.md quirk 9"),
    row(
        0x37,
        0x02,
        WATCH,
        "docs/data/fit4-observed.md DataSync event push",
    ),
];

/// Music upload over `28` and the `25/09` metadata reply.
///
/// Sources: `docs/data/music-upload.md` (file info, hash, chunk and completion stages).
///
/// The two music reads are the pre-upload check the CLI runs on the **upload connection** before
/// `28/02` (free space, format bitmap, stored-track count). They replace the separate capability
/// connection; the playlist list (`25/06`) stays out because an upload never needs it.
const UPLOAD_MUSIC: &[PolicyRow] = &[
    // File info, hash, consult ack, one chunk per watch request, and the completion ack.
    row(0x28, 0x02, HOST, "docs/data/music-upload.md 1. File info"),
    row(0x28, 0x03, HOST, "docs/data/music-upload.md 2. File hash"),
    row(0x28, 0x04, HOST, "docs/data/music-upload.md 3. Consult ack"),
    row(0x28, 0x06, HOST, "docs/data/music-upload.md 4. Chunks"),
    row(0x28, 0x07, HOST, "docs/data/music-upload.md 6. Completion"),
    // The pre-upload check, read on the same connection as the upload.
    row(
        0x25,
        0x04,
        HOST,
        "docs/data/music-upload.md One connection: pre-upload check",
    ),
    row(
        0x25,
        0x05,
        HOST,
        "docs/data/music-upload.md One connection: pre-upload check",
    ),
    row(
        0x25,
        0x04,
        WATCH,
        "docs/data/other.md music capabilities reply",
    ),
    row(0x25, 0x05, WATCH, "docs/data/other.md track list reply"),
    // The watch asks for the title and artist when it starts the upload.
    row(
        0x25,
        0x09,
        HOST,
        "docs/data/music-upload.md 5. Track metadata",
    ),
    // Watch-initiated steps: the file id, the consult, each chunk request, the result and error.
    row(
        0x28,
        0x02,
        WATCH,
        "docs/data/music-upload.md 1. File info reply",
    ),
    row(
        0x28,
        0x03,
        WATCH,
        "docs/data/music-upload.md 2. File id request",
    ),
    row(
        0x28,
        0x04,
        WATCH,
        "docs/data/music-upload.md 3. Upload consult",
    ),
    row(
        0x28,
        0x05,
        WATCH,
        "docs/data/music-upload.md 4. Chunk request",
    ),
    row(
        0x28,
        0x07,
        WATCH,
        "docs/data/music-upload.md 6. Completion request",
    ),
    row(
        0x28,
        0x08,
        WATCH,
        "docs/data/music-upload.md 7. Device error",
    ),
    row(
        0x25,
        0x09,
        WATCH,
        "docs/data/music-upload.md 5. Track metadata request",
    ),
];

/// Music deletion over `25/08`.
///
/// Sources: `docs/data/other.md`, "Music operations" (operation `1` deletes a playlist and
/// `4` deletes songs). One command, both directions; the layout is in
/// `docs/data/other.md`, "Music operations". No other music command is needed to delete, so this
/// table deliberately has no read rows: the screen reads the library with `fetch music` first.
const MUSIC_MANAGE: &[PolicyRow] = &[
    row(
        0x25,
        0x08,
        HOST,
        "docs/data/other.md music operations (MusicControl.MusicOperation)",
    ),
    row(
        0x25,
        0x08,
        WATCH,
        "docs/data/other.md music operation reply",
    ),
];

/// The only `27/03` operation values this build can send.
///
/// Operation `1` activates and `2` deletes. The intent row alone cannot inspect the payload, so
/// [`is_allowed_watchface_operation`] is called by the session immediately before it builds the
/// request; any other value is refused.
pub const WATCHFACE_OPERATIONS: [u8; 2] = [1, 2];

/// Whether `intent` may send `27/03` with `operation`.
///
/// Only [`Intent::WatchfaceManage`] may, and only for `activate` (`1`) or `delete` (`2`). This is
/// the operation-level half of the watchface-write gate: `is_allowed` opens `27/03` for the manage
/// intent, and this function refuses an arbitrary operation byte inside it. A read, sync, fetch,
/// pair, music upload or music delete intent never reaches it.
#[must_use]
pub fn is_allowed_watchface_operation(intent: Intent, operation: u8) -> bool {
    intent == Intent::WatchfaceManage && WATCHFACE_OPERATIONS.contains(&operation)
}

/// Event-alarm change over `08/01`, plus the fresh read and post-write readback.
///
/// Sources: `docs/data/other.md`, "Alarms" (the `08/01` item layout and the `08/03` read) and the
/// reference client's `Alarms.EventAlarmsRequest`, which re-encodes every event alarm on each
/// change and therefore makes `08/01` a whole-list replace. No smart-alarm row is present:
/// `08/02` and `08/04` are never sent by this intent.
const ALARM_MANAGE: &[PolicyRow] = &[
    row(
        0x08,
        0x03,
        HOST,
        "docs/data/other.md event alarms (fresh read)",
    ),
    row(
        0x08,
        0x01,
        HOST,
        "docs/data/other.md event alarms (full-list write)",
    ),
    row(
        0x08,
        0x03,
        WATCH,
        "docs/data/other.md event alarms reply / readback",
    ),
    row(
        0x08,
        0x01,
        WATCH,
        "docs/data/other.md event alarms write reply",
    ),
];

/// Watchface activate/delete over `27/03`, plus the reads needed before and after it.
///
/// Sources: `docs/data/watchfaces.md` §1 (operation `1` activates and `2` deletes, and both
/// re-read `27/02` afterwards). The
/// reads are the same `27/01`/`27/02`/`27/06` rows as [`area_rows`]'s `WATCHFACES`, repeated here
/// so this intent stands on its own; the layout is in `docs/data/watchfaces.md` §1. No `28` upload
/// row and no `27/05` confirmation: a plain activate/delete does not use either.
const WATCHFACE_MANAGE: &[PolicyRow] = &[
    row(
        0x27,
        0x01,
        HOST,
        "docs/data/watchfaces.md 1.1 parameters before/after a manage",
    ),
    row(
        0x27,
        0x02,
        HOST,
        "docs/data/watchfaces.md 1.2 installed faces before/after a manage",
    ),
    row(
        0x27,
        0x06,
        HOST,
        "docs/data/watchfaces.md 1.4 display names before/after a manage",
    ),
    row(
        0x27,
        0x03,
        HOST,
        "docs/data/watchfaces.md 1.5 activate/delete (WatchfaceOperation)",
    ),
    row(
        0x27,
        0x01,
        WATCH,
        "docs/data/watchfaces.md 1.1 parameters reply",
    ),
    row(
        0x27,
        0x02,
        WATCH,
        "docs/data/watchfaces.md 1.2 installed faces reply",
    ),
    row(
        0x27,
        0x06,
        WATCH,
        "docs/data/watchfaces.md 1.4 display names reply",
    ),
    row(
        0x27,
        0x03,
        WATCH,
        "docs/data/watchfaces.md 1.5 operation reply",
    ),
];

/// Commands that are never sent, with the reason shown to callers.
/// Sources: `docs/data/README.md` ("Not ported"), the documented request shapes, and
/// `AGENTS.md` live-watch rules.
///
/// `1a/05` is **not** on this list: it is the account-submission row every authenticated intent
/// carries ([`ACCOUNT`]), the same one `pair` uses. The account *switch* (`1a/01`–`1a/04`,
/// `1a/06`) stays here. `01/05` stays here for every intent, but `pair` carries the one
/// user-approved set-time row in [`PAIR_SET_TIME`]; [`deny_reason`] keeps returning its text for
/// other callers.
pub const DENIED: &[(u8, u8, &str)] = &[
    (0x01, 0x05, "set time (DeviceConfig.TimeRequest)"),
    (
        0x01,
        0x09,
        "activate-on-lift setting (DeviceConfig.ActivateOnLiftRequest)",
    ),
    (
        0x01,
        0x0d,
        "factory reset (DeviceConfig.FactoryResetRequest)",
    ),
    (
        0x01,
        0x1a,
        "wear-location setting (DeviceConfig.WearLocationRequest)",
    ),
    (0x01, 0x32, "set time zone (DeviceConfig.TimeZoneIdRequest)"),
    (
        0x02,
        0x04,
        "notification state setting (Notifications.NotificationStateRequest)",
    ),
    (0x03, 0x01, "write contacts (Contacts.OutgoingRequest)"),
    (0x09, 0x01, "OTA start query (OTA.StartQuery)"),
    (0x09, 0x02, "OTA upload (OTA.DataUpload)"),
    (0x09, 0x03, "OTA end (OTA.UploadDone)"),
    (
        0x19,
        0x01,
        "live RR-interval measurement (docs/data/README.md)",
    ),
    (
        0x25,
        0x01,
        "music playback control (MusicControl.MusicStatusRequest)",
    ),
    (0x2a, 0x02, "app install/upload (App.InstallRequest)"),
    (
        0x2c,
        0x02,
        "watch-initiated file upload (docs/data/files.md)",
    ),
    (
        0x2c,
        0x07,
        "watch-initiated file upload (docs/data/files.md)",
    ),
    (0x1a, 0x01, "account switch (AccountRelated)"),
    (0x1a, 0x02, "account switch (AccountRelated)"),
    (0x1a, 0x03, "account switch (AccountRelated)"),
    (0x1a, 0x04, "account switch (AccountRelated)"),
    (0x1a, 0x06, "account switch (AccountRelated)"),
];

/// Per-area host-to-watch requests and their watch-to-host replies.
/// Sources are the matching page under `docs/data/`.
fn area_rows(area: Area) -> &'static [PolicyRow] {
    const DEVICE: &[PolicyRow] = &[
        row(0x01, 0x07, HOST, "docs/data/device.md product info"),
        row(0x01, 0x08, HOST, "docs/data/device.md battery"),
        row(0x01, 0x31, HOST, "docs/data/device.md file-sync flags"),
        row(0x01, 0x3d, HOST, "docs/data/device.md wear status"),
        row(0x01, 0x35, HOST, "docs/data/device.md connect status"),
        row(0x01, 0x07, WATCH, "docs/data/device.md product info reply"),
        row(0x01, 0x08, WATCH, "docs/data/device.md battery reply"),
        row(0x01, 0x27, WATCH, "docs/data/device.md battery push"),
        row(
            0x01,
            0x31,
            WATCH,
            "docs/data/device.md file-sync flags reply",
        ),
        row(0x01, 0x3d, WATCH, "docs/data/device.md wear status reply"),
        row(
            0x01,
            0x35,
            WATCH,
            "docs/data/device.md connect status reply",
        ),
    ];
    const ACTIVITY: &[PolicyRow] = &[
        row(0x07, 0x03, HOST, "docs/data/activity.md daily totals"),
        row(0x07, 0x0a, HOST, "docs/data/activity.md count"),
        row(0x07, 0x0b, HOST, "docs/data/activity.md data"),
        row(
            0x07,
            0x03,
            WATCH,
            "docs/data/activity.md daily totals reply",
        ),
        row(0x07, 0x0a, WATCH, "docs/data/activity.md count reply"),
        row(0x07, 0x0b, WATCH, "docs/data/activity.md data reply"),
    ];
    const SLEEP: &[PolicyRow] = &[
        row(0x07, 0x0c, HOST, "docs/data/sleep.md basic periods count"),
        row(0x07, 0x0d, HOST, "docs/data/sleep.md basic periods"),
        row(
            0x07,
            0x0c,
            WATCH,
            "docs/data/sleep.md basic periods count reply",
        ),
        row(0x07, 0x0d, WATCH, "docs/data/sleep.md basic periods reply"),
    ];
    const WORKOUTS: &[PolicyRow] = &[
        row(0x17, 0x15, HOST, "docs/data/workouts.md 1. capability"),
        row(0x17, 0x07, HOST, "docs/data/workouts.md 2. count"),
        row(0x17, 0x08, HOST, "docs/data/workouts.md 17/08 summary"),
        row(
            0x17,
            0x0a,
            HOST,
            "docs/data/workouts.md 17/0A sample series",
        ),
        row(0x17, 0x0c, HOST, "docs/data/workouts.md pace"),
        row(0x17, 0x14, HOST, "docs/data/workouts.md SpO2"),
        row(0x17, 0x16, HOST, "docs/data/workouts.md sections"),
        row(0x17, 0x15, WATCH, "docs/data/workouts.md 1. reply"),
        row(0x17, 0x07, WATCH, "docs/data/workouts.md 2. reply"),
        row(0x17, 0x08, WATCH, "docs/data/workouts.md summary reply"),
        row(0x17, 0x0a, WATCH, "docs/data/workouts.md sample reply"),
        row(0x17, 0x0c, WATCH, "docs/data/workouts.md pace reply"),
        row(0x17, 0x14, WATCH, "docs/data/workouts.md SpO2 reply"),
        row(0x17, 0x16, WATCH, "docs/data/workouts.md sections reply"),
    ];
    const ALARMS: &[PolicyRow] = &[
        row(0x08, 0x03, HOST, "docs/data/other.md event alarms"),
        row(0x08, 0x04, HOST, "docs/data/other.md smart alarm"),
        row(0x08, 0x03, WATCH, "docs/data/other.md event alarms reply"),
        row(0x08, 0x04, WATCH, "docs/data/other.md smart alarm reply"),
    ];
    const WATCHFACES: &[PolicyRow] = &[
        row(0x27, 0x01, HOST, "docs/data/other.md watchface parameters"),
        row(0x27, 0x02, HOST, "docs/data/other.md installed faces"),
        row(0x27, 0x06, HOST, "docs/data/other.md display names"),
        row(
            0x27,
            0x01,
            WATCH,
            "docs/data/other.md watchface parameters reply",
        ),
        row(
            0x27,
            0x02,
            WATCH,
            "docs/data/other.md installed faces reply",
        ),
        row(0x27, 0x06, WATCH, "docs/data/other.md display names reply"),
    ];
    const APPS: &[PolicyRow] = &[
        row(0x2a, 0x06, HOST, "docs/data/other.md app parameters"),
        row(0x2a, 0x03, HOST, "docs/data/other.md installed apps"),
        row(0x2a, 0x06, WATCH, "docs/data/other.md app parameters reply"),
        row(0x2a, 0x03, WATCH, "docs/data/other.md installed apps reply"),
    ];
    const MUSIC: &[PolicyRow] = &[
        row(0x25, 0x04, HOST, "docs/data/other.md music capabilities"),
        row(0x25, 0x05, HOST, "docs/data/other.md track list"),
        row(0x25, 0x06, HOST, "docs/data/other.md playlists"),
        row(
            0x25,
            0x04,
            WATCH,
            "docs/data/other.md music capabilities reply",
        ),
        row(0x25, 0x05, WATCH, "docs/data/other.md track list reply"),
        row(0x25, 0x06, WATCH, "docs/data/other.md playlists reply"),
    ];
    const CONTACTS: &[PolicyRow] = &[
        row(0x03, 0x02, HOST, "docs/data/other.md contact capacity"),
        row(
            0x03,
            0x02,
            WATCH,
            "docs/data/other.md contact capacity reply",
        ),
    ];
    const FILES: &[PolicyRow] = &[
        row(0x01, 0x31, HOST, "docs/data/files.md settingRelated gate"),
        row(0x01, 0x31, WATCH, "docs/data/files.md settingRelated reply"),
        row(
            0x17,
            0x07,
            HOST,
            "docs/data/files.md workout list for <n>_gps.bin / <n>_pdr.bin (HuaweiFileReader)",
        ),
        row(0x17, 0x07, WATCH, "docs/data/files.md workout list reply"),
        row(0x2c, 0x01, HOST, "docs/data/files.md init 2C/01"),
        row(0x2c, 0x03, HOST, "docs/data/files.md info 2C/03"),
        row(0x2c, 0x04, HOST, "docs/data/files.md block 2C/04"),
        row(0x2c, 0x06, HOST, "docs/data/files.md complete 2C/06"),
        row(0x2c, 0x01, WATCH, "docs/data/files.md init reply"),
        row(0x2c, 0x03, WATCH, "docs/data/files.md info reply"),
        row(0x2c, 0x05, WATCH, "docs/data/files.md data push 2C/05"),
        row(0x0a, 0x01, HOST, "docs/data/files.md init 0A/01"),
        row(0x0a, 0x02, HOST, "docs/data/files.md params 0A/02"),
        row(0x0a, 0x03, HOST, "docs/data/files.md info 0A/03"),
        row(0x0a, 0x04, HOST, "docs/data/files.md block 0A/04"),
        row(0x0a, 0x06, HOST, "docs/data/files.md complete 0A/06"),
        row(0x0a, 0x01, WATCH, "docs/data/files.md init 0A/01 reply"),
        row(0x0a, 0x02, WATCH, "docs/data/files.md params reply"),
        row(0x0a, 0x03, WATCH, "docs/data/files.md info reply"),
        row(0x0a, 0x05, WATCH, "docs/data/files.md data push 0A/05"),
    ];
    const P2P: &[PolicyRow] = &[
        row(0x34, 0x01, HOST, "docs/data/p2p.md exchange"),
        row(0x34, 0x01, WATCH, "docs/data/p2p.md exchange"),
    ];

    match area {
        Area::Capabilities => CAPABILITIES,
        Area::Device => DEVICE,
        Area::Activity => ACTIVITY,
        Area::Sleep => SLEEP,
        Area::Workouts => WORKOUTS,
        Area::Alarms => ALARMS,
        Area::Watchfaces => WATCHFACES,
        Area::Apps => APPS,
        Area::Music => MUSIC,
        Area::Contacts => CONTACTS,
        Area::Files => FILES,
        Area::P2p => P2P,
    }
}

/// Returns the reason a command is always refused, if it is on the deny-list.
pub fn deny_reason(service: u8, command: u8) -> Option<&'static str> {
    DENIED
        .iter()
        .find(|&&(denied_service, denied_command, _)| {
            denied_service == service && denied_command == command
        })
        .map(|&(_, _, reason)| reason)
}

/// Whether `intent` may exchange `service`/`command` in `direction`.
///
/// Watch-initiated replies are part of each area's table; the pushes in
/// [`IGNORABLE_UNSOLICITED`] are accepted in every intent that opens a session. `Diagnose`
/// never opens one, so it allows nothing.
pub fn is_allowed(intent: Intent, service: u8, command: u8, direction: Direction) -> bool {
    // `01/05` is on [`DENIED`] for every intent, with one cited exception: the set-time a legacy
    // `pair` sends ([`PAIR_SET_TIME`]).
    let pair_set_time = intent == Intent::Pair && service == 0x01 && command == 0x05;
    if direction == Direction::HostToWatch
        && !pair_set_time
        && deny_reason(service, command).is_some()
    {
        return false;
    }
    allowed_commands(intent)
        .any(|row| row.service == service && row.command == command && row.direction == direction)
}

/// Every row `intent` permits, deduplicated, in table order.
pub fn allowed_commands(intent: Intent) -> impl Iterator<Item = PolicyRow> {
    let mut rows: Vec<PolicyRow> = Vec::new();
    let mut push = |candidates: &[PolicyRow]| {
        for &candidate in candidates {
            if !rows.contains(&candidate) {
                rows.push(candidate);
            }
        }
    };

    match intent {
        Intent::Diagnose => {}
        Intent::Probe => {
            push(&[row(
                0x01,
                0x01,
                HOST,
                "docs/fit4-connection-flow.md step 1 (probe sends only this)",
            )]);
            push(&[row(
                0x01,
                0x01,
                WATCH,
                "docs/fit4-connection-flow.md step 1 reply",
            )]);
            push(PUSHES);
        }
        Intent::Pair => {
            push(AUTH_RECONNECT);
            push(AUTH_BIND);
            push(CAPABILITIES);
            push(ACCOUNT);
            push(PAIR_SET_TIME);
            push(PUSHES);
        }
        Intent::Fetch(area) => {
            push(AUTH_RECONNECT);
            push(CAPABILITIES);
            push(ACCOUNT);
            push(area_rows(area));
            push(PUSHES);
        }
        Intent::UploadMusic => {
            push(AUTH_RECONNECT);
            push(CAPABILITIES);
            push(ACCOUNT);
            push(UPLOAD_MUSIC);
            push(PUSHES);
        }
        Intent::MusicManage => {
            push(AUTH_RECONNECT);
            push(CAPABILITIES);
            push(ACCOUNT);
            push(MUSIC_MANAGE);
            push(PUSHES);
        }
        Intent::WatchfaceManage => {
            push(AUTH_RECONNECT);
            push(CAPABILITIES);
            push(ACCOUNT);
            push(WATCHFACE_MANAGE);
            push(PUSHES);
        }
        Intent::AlarmManage => {
            push(AUTH_RECONNECT);
            push(CAPABILITIES);
            push(ACCOUNT);
            push(ALARM_MANAGE);
            push(PUSHES);
        }
    }

    rows.into_iter()
}

impl fmt::Display for Direction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Direction::HostToWatch => "send",
            Direction::WatchToHost => "recv",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Commands that must never be sent, whatever the intent or area.
    const FORBIDDEN: &[(u8, u8)] = &[
        (0x01, 0x05), // SetTime
        (0x01, 0x09), // activate on lift (setting)
        (0x01, 0x0d), // factory reset
        (0x01, 0x1a), // wear location (setting)
        (0x01, 0x32), // time zone
        (0x02, 0x04), // notification state
        (0x09, 0x01), // OTA start
        (0x09, 0x02), // OTA upload
        (0x19, 0x01), // live measurement
        (0x25, 0x01), // music playback
        (0x2a, 0x02), // app upload
        (0x2c, 0x02), // file upload
        (0x1a, 0x01), // account switch
        (0x1a, 0x06), // account switch
    ];

    fn every_intent() -> Vec<Intent> {
        let mut intents = vec![
            Intent::Probe,
            Intent::Diagnose,
            Intent::Pair,
            Intent::UploadMusic,
            Intent::MusicManage,
            Intent::WatchfaceManage,
            Intent::AlarmManage,
        ];
        intents.extend(Area::ALL.into_iter().map(Intent::Fetch));
        intents
    }

    #[test]
    fn time_settings_reset_ota_and_uploads_are_refused_for_every_intent() {
        for intent in every_intent() {
            for &(service, command) in FORBIDDEN {
                // The one user-approved exception, covered by its own test below.
                if intent == Intent::Pair && (service, command) == (0x01, 0x05) {
                    continue;
                }
                assert!(
                    !is_allowed(intent, service, command, Direction::HostToWatch),
                    "intent {intent:?} allowed forbidden {service:02x}/{command:02x}"
                );
                assert!(
                    !is_allowed(intent, service, command, Direction::WatchToHost),
                    "intent {intent:?} accepted forbidden push {service:02x}/{command:02x}"
                );
            }
        }
    }

    /// `pair` may send one `01/05` (see [`PAIR_SET_TIME`]); no other intent may, and the deny list
    /// keeps its text so a refusal elsewhere still explains itself.
    #[test]
    fn pair_may_set_the_time_once_and_every_other_intent_may_not() {
        assert!(is_allowed(Intent::Pair, 0x01, 0x05, Direction::HostToWatch));
        assert!(is_allowed(Intent::Pair, 0x01, 0x05, Direction::WatchToHost));
        assert!(
            deny_reason(0x01, 0x05).is_some(),
            "01/05 stays on DENIED for the other intents' refusal reason"
        );
        for intent in every_intent() {
            if intent == Intent::Pair {
                continue;
            }
            for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                assert!(
                    !is_allowed(intent, 0x01, 0x05, direction),
                    "intent {intent:?} must not set the time"
                );
            }
        }
    }

    #[test]
    fn the_deny_list_explains_every_forbidden_command() {
        for &(service, command) in FORBIDDEN {
            assert!(
                deny_reason(service, command).is_some(),
                "missing reason for {service:02x}/{command:02x}"
            );
        }
    }

    #[test]
    fn probe_sends_only_the_link_parameters_query() {
        assert!(is_allowed(
            Intent::Probe,
            0x01,
            0x01,
            Direction::HostToWatch
        ));
        assert!(is_allowed(
            Intent::Probe,
            0x01,
            0x01,
            Direction::WatchToHost
        ));
        // Authentication and device status need a session probe never starts.
        assert!(!is_allowed(
            Intent::Probe,
            0x01,
            0x16,
            Direction::HostToWatch
        ));
        assert!(!is_allowed(
            Intent::Probe,
            0x01,
            0x33,
            Direction::HostToWatch
        ));
        assert!(!is_allowed(
            Intent::Probe,
            0x1a,
            0x05,
            Direction::HostToWatch
        ));
    }

    #[test]
    fn diagnose_allows_nothing_because_it_never_connects() {
        for service in 0x00..=0x3f {
            for command in 0x00..=0x3f {
                assert!(!is_allowed(
                    Intent::Diagnose,
                    service,
                    command,
                    Direction::HostToWatch
                ));
                assert!(!is_allowed(
                    Intent::Diagnose,
                    service,
                    command,
                    Direction::WatchToHost
                ));
            }
        }
    }

    #[test]
    fn pair_covers_the_documented_sequence() {
        for (service, command) in [
            (0x01, 0x01),
            (0x01, 0x16),
            (0x01, 0x33),
            (0x01, 0x2c),
            (0x01, 0x28),
            (0x01, 0x0f),
            (0x01, 0x0e),
            (0x1a, 0x05),
        ] {
            assert!(
                is_allowed(Intent::Pair, service, command, Direction::HostToWatch),
                "pair should send {service:02x}/{command:02x}"
            );
        }
        // Pair also discovers capabilities before submitting the account id.
        for (service, command) in [(0x01, 0x02), (0x01, 0x03), (0x01, 0x37)] {
            assert!(is_allowed(
                Intent::Pair,
                service,
                command,
                Direction::HostToWatch
            ));
        }
    }

    #[test]
    fn fetch_and_upload_submit_the_account_but_never_bind_or_switch_it() {
        for intent in Area::ALL.into_iter().map(Intent::Fetch).chain([
            Intent::UploadMusic,
            Intent::MusicManage,
            Intent::WatchfaceManage,
            Intent::AlarmManage,
        ]) {
            assert!(
                is_allowed(intent, 0x1a, 0x05, Direction::HostToWatch),
                "{intent:?} must submit the account"
            );
            assert!(
                is_allowed(intent, 0x1a, 0x05, Direction::WatchToHost),
                "{intent:?} must accept the 1a/05 reply"
            );
            // The submission never carries the bind or the account switch.
            for (service, command) in [
                (0x1a, 0x01),
                (0x1a, 0x02),
                (0x1a, 0x03),
                (0x1a, 0x04),
                (0x1a, 0x06),
                (0x01, 0x2c),
                (0x01, 0x0e),
                (0x01, 0x0f),
            ] {
                assert!(
                    !is_allowed(intent, service, command, Direction::HostToWatch),
                    "{intent:?} must not send {service:02x}/{command:02x}"
                );
            }
            // Reconnect is allowed, so link parameters plus HiChain op 2 work.
            assert!(is_allowed(intent, 0x01, 0x28, Direction::HostToWatch));
        }
        // `pair` submits the account itself (and may bind).
        assert!(is_allowed(Intent::Pair, 0x1a, 0x05, Direction::HostToWatch));
        assert!(is_allowed(Intent::Pair, 0x1a, 0x05, Direction::WatchToHost));
    }

    #[test]
    fn the_probe_intent_still_never_submits_the_account() {
        // `probe` stops after the link-parameters round trip and never authenticates.
        assert!(!is_allowed(
            Intent::Probe,
            0x1a,
            0x05,
            Direction::HostToWatch
        ));
        assert!(!is_allowed(
            Intent::Probe,
            0x1a,
            0x05,
            Direction::WatchToHost
        ));
    }

    #[test]
    fn areas_do_not_leak_into_each_other() {
        assert!(is_allowed(
            Intent::Fetch(Area::Activity),
            0x07,
            0x0b,
            Direction::HostToWatch
        ));
        assert!(!is_allowed(
            Intent::Fetch(Area::Activity),
            0x07,
            0x0d,
            Direction::HostToWatch
        ));
        assert!(is_allowed(
            Intent::Fetch(Area::Sleep),
            0x07,
            0x0d,
            Direction::HostToWatch
        ));
        assert!(is_allowed(
            Intent::Fetch(Area::Workouts),
            0x17,
            0x0a,
            Direction::HostToWatch
        ));
        assert!(!is_allowed(
            Intent::Fetch(Area::Workouts),
            0x07,
            0x03,
            Direction::HostToWatch
        ));
        assert!(is_allowed(
            Intent::Fetch(Area::Capabilities),
            0x01,
            0x37,
            Direction::HostToWatch
        ));
        assert!(is_allowed(
            Intent::Fetch(Area::Contacts),
            0x03,
            0x02,
            Direction::HostToWatch
        ));
        assert!(is_allowed(
            Intent::Fetch(Area::P2p),
            0x34,
            0x01,
            Direction::HostToWatch
        ));
    }

    #[test]
    fn file_area_allows_the_protocol_replies_it_must_send() {
        let files = Intent::Fetch(Area::Files);
        for (service, command) in [
            (0x2c, 0x01),
            (0x2c, 0x03),
            (0x2c, 0x04),
            (0x2c, 0x06),
            (0x0a, 0x01),
            (0x0a, 0x04),
            (0x0a, 0x06),
        ] {
            assert!(
                is_allowed(files, service, command, Direction::HostToWatch),
                "files should send {service:02x}/{command:02x}"
            );
        }
        assert!(is_allowed(files, 0x2c, 0x05, Direction::WatchToHost));
        assert!(is_allowed(files, 0x0a, 0x05, Direction::WatchToHost));
    }

    #[test]
    fn upload_music_allows_only_the_file_upload_and_metadata_exchange() {
        let upload = Intent::UploadMusic;
        for (service, command) in [
            (0x28, 0x02),
            (0x28, 0x03),
            (0x28, 0x04),
            (0x28, 0x05),
            (0x28, 0x07),
            (0x28, 0x08),
            (0x25, 0x09),
        ] {
            assert!(
                is_allowed(upload, service, command, Direction::WatchToHost),
                "upload should accept {service:02x}/{command:02x}"
            );
        }
        for (service, command) in [
            (0x28, 0x02),
            (0x28, 0x03),
            (0x28, 0x04),
            (0x28, 0x06),
            (0x28, 0x07),
        ] {
            assert!(
                is_allowed(upload, service, command, Direction::HostToWatch),
                "upload should send {service:02x}/{command:02x}"
            );
        }
        assert!(is_allowed(upload, 0x25, 0x09, Direction::HostToWatch));
        // The pre-upload check runs on the upload connection: `25/04` and `25/05` in both
        // directions, and nothing else from the music read.
        for direction in [Direction::HostToWatch, Direction::WatchToHost] {
            for (service, command) in [(0x25, 0x04), (0x25, 0x05)] {
                assert!(
                    is_allowed(upload, service, command, direction),
                    "upload should exchange {service:02x}/{command:02x} {direction}"
                );
            }
        }
        // The watch drives every step; the client never sends its own chunk request, and it never
        // sends the device-error reply.
        assert!(!is_allowed(upload, 0x28, 0x05, Direction::HostToWatch));
        assert!(!is_allowed(upload, 0x28, 0x08, Direction::HostToWatch));
        // Playlists are not part of an upload, and playback/write commands stay out.
        for (service, command, direction) in [
            (0x25, 0x06, Direction::HostToWatch),
            (0x25, 0x01, Direction::HostToWatch),
            (0x27, 0x03, Direction::HostToWatch),
        ] {
            assert!(
                !is_allowed(upload, service, command, direction),
                "upload must not send {service:02x}/{command:02x}"
            );
        }
    }

    #[test]
    fn fetch_never_sends_music_upload_commands() {
        for intent in Area::ALL.into_iter().map(Intent::Fetch) {
            for (service, command) in [
                (0x28, 0x02),
                (0x28, 0x03),
                (0x28, 0x04),
                (0x28, 0x06),
                (0x28, 0x07),
                (0x25, 0x09),
            ] {
                assert!(
                    !is_allowed(intent, service, command, Direction::HostToWatch),
                    "fetch {intent:?} must not send upload {service:02x}/{command:02x}"
                );
            }
        }
    }

    #[test]
    fn music_manage_allows_only_the_operation_command() {
        let manage = Intent::MusicManage;
        // The one command, both directions.
        assert!(is_allowed(manage, 0x25, 0x08, Direction::HostToWatch));
        assert!(is_allowed(manage, 0x25, 0x08, Direction::WatchToHost));
        assert!(is_allowed(manage, 0x1a, 0x05, Direction::HostToWatch));

        // It carries no read, no upload and no playback command.
        for (service, command) in [
            (0x25, 0x01),
            (0x25, 0x04),
            (0x25, 0x05),
            (0x25, 0x06),
            (0x25, 0x07),
            (0x25, 0x09),
            (0x28, 0x02),
            (0x28, 0x06),
            (0x27, 0x03),
            (0x2a, 0x02),
        ] {
            for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                assert!(
                    !is_allowed(manage, service, command, direction),
                    "music manage must not use {service:02x}/{command:02x}"
                );
            }
        }

        // Every other intent, writes included, refuses the operation command in both directions.
        for intent in every_intent() {
            if intent == Intent::MusicManage {
                continue;
            }
            for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                assert!(
                    !is_allowed(intent, 0x25, 0x08, direction),
                    "intent {intent:?} must not use 25/08"
                );
            }
        }
        // It is not on the deny-list: the manage intent is the one that opens it.
        assert_eq!(deny_reason(0x25, 0x08), None);
        assert!(!is_allowed(
            Intent::Fetch(Area::Music),
            0x25,
            0x08,
            Direction::HostToWatch
        ));
        assert!(!is_allowed(
            Intent::Fetch(Area::Music),
            0x25,
            0x08,
            Direction::WatchToHost
        ));
        assert!(!is_allowed(
            Intent::UploadMusic,
            0x25,
            0x08,
            Direction::HostToWatch
        ));
    }

    #[test]
    fn watchface_manage_allows_only_27_03_and_the_reads_it_needs() {
        let manage = Intent::WatchfaceManage;
        // The operation and the list reads it brackets, both directions.
        for (service, command) in [(0x27, 0x01), (0x27, 0x02), (0x27, 0x03), (0x27, 0x06)] {
            assert!(
                is_allowed(manage, service, command, Direction::HostToWatch),
                "watchface manage should send {service:02x}/{command:02x}"
            );
            assert!(
                is_allowed(manage, service, command, Direction::WatchToHost),
                "watchface manage should accept {service:02x}/{command:02x}"
            );
        }
        assert!(is_allowed(manage, 0x1a, 0x05, Direction::HostToWatch));

        // No `28` upload, no `27/05` confirmation, no app, music or playback command.
        for (service, command) in [
            (0x27, 0x04),
            (0x27, 0x05),
            (0x28, 0x02),
            (0x28, 0x06),
            (0x2a, 0x02),
            (0x25, 0x08),
            (0x25, 0x01),
        ] {
            for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                assert!(
                    !is_allowed(manage, service, command, direction),
                    "watchface manage must not use {service:02x}/{command:02x}"
                );
            }
        }

        // Every other intent, reads included, refuses the operation in both directions.
        for intent in every_intent() {
            if intent == Intent::WatchfaceManage {
                continue;
            }
            for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                assert!(
                    !is_allowed(intent, 0x27, 0x03, direction),
                    "intent {intent:?} must not use 27/03"
                );
            }
        }
        // It is no longer on the deny-list: the manage intent alone opens it, and the
        // operation-level gate below narrows the bytes inside that intent.
        assert_eq!(deny_reason(0x27, 0x03), None);
        assert!(!is_allowed(
            Intent::Fetch(Area::Watchfaces),
            0x27,
            0x03,
            Direction::HostToWatch
        ));
        assert!(!is_allowed(
            Intent::UploadMusic,
            0x27,
            0x03,
            Direction::HostToWatch
        ));
        assert!(!is_allowed(
            Intent::MusicManage,
            0x27,
            0x03,
            Direction::HostToWatch
        ));
    }

    #[test]
    fn alarm_manage_allows_only_the_event_alarm_read_and_write() {
        let manage = Intent::AlarmManage;
        for (service, command) in [(0x08, 0x01), (0x08, 0x03)] {
            assert!(
                is_allowed(manage, service, command, Direction::HostToWatch),
                "alarm manage should send {service:02x}/{command:02x}"
            );
            assert!(
                is_allowed(manage, service, command, Direction::WatchToHost),
                "alarm manage should accept {service:02x}/{command:02x}"
            );
        }
        assert!(is_allowed(manage, 0x1a, 0x05, Direction::HostToWatch));

        // The smart alarm is read and written by separate commands this intent never sends.
        for (service, command) in [(0x08, 0x02), (0x08, 0x04)] {
            for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                assert!(
                    !is_allowed(manage, service, command, direction),
                    "alarm manage must not use {service:02x}/{command:02x}"
                );
            }
        }

        // Every other intent refuses the event-alarm write in both directions.
        for intent in every_intent() {
            if intent == Intent::AlarmManage {
                continue;
            }
            for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                assert!(
                    !is_allowed(intent, 0x08, 0x01, direction),
                    "intent {intent:?} must not use 08/01"
                );
            }
        }
        assert_eq!(deny_reason(0x08, 0x01), None);
        assert!(!is_allowed(
            Intent::Fetch(Area::Alarms),
            0x08,
            0x01,
            Direction::HostToWatch
        ));
    }

    #[test]
    fn watchface_operations_allow_only_activate_and_delete_in_the_manage_intent() {
        assert_eq!(WATCHFACE_OPERATIONS, [1, 2]);
        for operation in WATCHFACE_OPERATIONS {
            assert!(is_allowed_watchface_operation(
                Intent::WatchfaceManage,
                operation
            ));
        }
        for operation in [0, 3, 4, 0x7f, 0xff] {
            assert!(
                !is_allowed_watchface_operation(Intent::WatchfaceManage, operation),
                "{operation} is not a documented operation"
            );
        }
        for intent in every_intent() {
            if intent == Intent::WatchfaceManage {
                continue;
            }
            for operation in WATCHFACE_OPERATIONS {
                assert!(
                    !is_allowed_watchface_operation(intent, operation),
                    "intent {intent:?} must not send a watchface operation"
                );
            }
        }
    }

    #[test]
    fn ignorable_pushes_are_allowed_in_every_connecting_intent() {
        for intent in [
            Intent::Probe,
            Intent::Pair,
            Intent::UploadMusic,
            Intent::MusicManage,
            Intent::WatchfaceManage,
            Intent::AlarmManage,
        ]
        .into_iter()
        .chain(Area::ALL.into_iter().map(Intent::Fetch))
        {
            for [service, command] in IGNORABLE_UNSOLICITED {
                assert!(is_allowed(intent, service, command, Direction::WatchToHost));
            }
        }
        // The first two are the watch's own handshake pushes; 0x37/0x01 and 0x37/0x02 came from live runs.
        assert_eq!(
            IGNORABLE_UNSOLICITED,
            [[0x01, 0x3d], [0x37, 0x04], [0x37, 0x01], [0x37, 0x02]]
        );
    }

    #[test]
    fn area_names_round_trip() {
        for area in Area::ALL {
            assert_eq!(Area::from_name(area.name()), Some(area));
        }
        assert_eq!(Area::from_name("all"), None);
    }

    #[test]
    fn the_account_submission_belongs_to_the_authenticated_intents() {
        for intent in every_intent() {
            assert_eq!(
                is_allowed(intent, 0x1a, 0x05, Direction::HostToWatch),
                matches!(
                    intent,
                    Intent::Pair
                        | Intent::UploadMusic
                        | Intent::MusicManage
                        | Intent::WatchfaceManage
                        | Intent::AlarmManage
                        | Intent::Fetch(_)
                ),
                "intent {intent:?} has the wrong account submission rule"
            );
            // 1a/05 is the submission, never the switch or the bind.
            for command in [0x01_u8, 0x02, 0x03, 0x04, 0x06] {
                for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                    assert!(
                        !is_allowed(intent, 0x1a, command, direction),
                        "intent {intent:?} allowed account command {command:02x}"
                    );
                }
            }
        }
    }
}

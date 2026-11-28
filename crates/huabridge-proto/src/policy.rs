//! Command policy: which service/command pairs an intent may send or accept.
//!
//! The tables are allow-lists built from the real-watch flow in
//! `docs/fit4-connection-flow.md`, the per-area byte layouts in `docs/data/*.md`, the Swift
//! mocks' forbidden-command lists (`macos/Tests/HuaweiFitCLITests/Support/MockWatch.swift`)
//! and Gadgetbridge's request classes. Anything not listed is refused, so time, settings,
//! sync, reset, account switch, OTA, uploads and live measurements can never be sent by
//! accident. Every row cites its source.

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

/// Data area a `Fetch` intent reads. Mirrors `HuaweiDataArea` in
/// `macos/Sources/HuaweiWatchData/HuaweiWatchData.swift`.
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

    /// CLI name of the area, matching `HuaweiDataArea.rawValue`.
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
    /// Its rows are exactly the commands Gadgetbridge's music upload sends
    /// (`HuaweiSupportProvider.onInstallApp`, `AsynchronousResponse.handleFileUpload` and
    /// `HuaweiMusicManager.uploadMusicInfo`); see `docs/data/music-upload.md`.
    UploadMusic,
    /// Authenticate with a stored credential and delete watch playlists and songs
    /// (`delete-music`).
    ///
    /// Its rows are exactly `25/08` in both directions, the `MusicOperation` command
    /// (`devices/huawei/packets/MusicControl.java`, `MusicOperation`; the delete operations are
    /// sent by `MusicManagerActivity.deletePlaylistFromDevice` and `deleteMusicFromDevice`). It
    /// never sends a read or another write; see `docs/data/other.md`, "Music operations".
    MusicManage,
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

/// Watch-initiated pushes Gadgetbridge routes to `AsynchronousResponse` and which this host
/// skips instead of failing the session.
///
/// Port of `HuaweiCommandSession.ignorableUnsolicited`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCommandSession.swift`); observed in
/// `docs/fit4-connection-flow.md` ("Unsolicited pushes arrive in the same read batch as replies").
pub const IGNORABLE_UNSOLICITED: [[u8; 2]; 3] = [
    // 0x01/0x3D WearStatus, pushed right after the HiChain bind completes.
    [0x01, 0x3d],
    // 0x37/0x04 DataSync DictDataCommand, pushed right after 0x1A/0x05.
    [0x37, 0x04],
    // 0x37/0x01 DataSync config push, sent periodically by the Fit 4 during fetch and upload
    // (docs/data/fit4-observed.md quirk 13). Without the user-approved reply experiment
    // (`Experiment::DATASYNC_REPLY`) receiving it never makes the host send anything.
    [0x37, 0x01],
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
    row(
        0x01,
        0x13,
        HOST,
        "macos/HuaweiWatchCore/HuaweiAuthentication.swift legacy auth",
    ),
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
        "macos/HuaweiWatchCore/HuaweiAuthentication.swift legacy reply",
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
/// Gadgetbridge queues `SendExtendedAccountRequest` on **every** connection
/// (`service/devices/huawei/HuaweiSupportProvider.java:1056`). The Fit 4 ended a connection about
/// 26 s after it opened until this host sent it too (`docs/data/fit4-observed.md` quirk 8), so
/// `pair`, `fetch` and `upload-music` all carry the row. It is the account **submission**, not the
/// switch: `1a/01`–`1a/04` and `1a/06` stay on [`DENIED`].
const ACCOUNT: &[PolicyRow] = &[
    row(0x1a, 0x05, HOST, "docs/fit4-connection-flow.md step 8"),
    row(0x1a, 0x05, WATCH, "docs/fit4-connection-flow.md step 8"),
];

/// The `01/07` product-information read a write connection makes before it changes the watch.
///
/// The reply's tag `0a` is the device-reported product model, which the front ends compare with the
/// profile selected from the Bluetooth name (`docs/devices/verification.md`, "Write identity").
/// Only the write intents carry the row: a read already gets `01/07` from
/// [`Area::Device`](crate::policy::Area::Device), and a name-selected read path does not need the
/// extra round trip.
const IDENTITY: &[PolicyRow] = &[
    row(
        0x01,
        0x07,
        HOST,
        "docs/data/device.md product info (write identity check)",
    ),
    row(
        0x01,
        0x07,
        WATCH,
        "docs/data/device.md product info reply (write identity check)",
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
];

/// Music upload over `28` and the `25/09` metadata reply.
///
/// Sources: `service/devices/huawei/HuaweiSupportProvider.java` in a Gadgetbridge checkout
/// (`onInstallApp`), `AsynchronousResponse.java` (`handleFileUpload` and the
/// `UploadMusicFileInfo` branch), `packets/FileUpload.java` and `packets/MusicControl.java`.
/// The sequence is written out in `docs/data/music-upload.md`.
const UPLOAD_MUSIC: &[PolicyRow] = &[
    // File info, hash, consult ack, one chunk per watch request, and the completion ack.
    row(0x28, 0x02, HOST, "docs/data/music-upload.md 1. File info"),
    row(0x28, 0x03, HOST, "docs/data/music-upload.md 2. File hash"),
    row(0x28, 0x04, HOST, "docs/data/music-upload.md 3. Consult ack"),
    row(0x28, 0x06, HOST, "docs/data/music-upload.md 4. Chunks"),
    row(0x28, 0x07, HOST, "docs/data/music-upload.md 6. Completion"),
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
/// Sources: `devices/huawei/packets/MusicControl.java` in a Gadgetbridge checkout
/// (`MusicOperation`), `service/devices/huawei/requests/SendMusicOperation.java` and
/// `activities/musicmanager/MusicManagerActivity.java` (`deletePlaylistFromDevice` operation `1`,
/// `deleteMusicFromDevice` operation `4`). One command, both directions; the layout is in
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
/// `Watchface.WatchfaceOperation.operationActive` is `1` and `operationDelete` is `2`
/// (`devices/huawei/packets/Watchface.java`). The intent row alone cannot inspect the payload, so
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

/// Watchface activate/delete over `27/03`, plus the reads needed before and after it.
///
/// Sources: `devices/huawei/packets/Watchface.java` in a Gadgetbridge checkout
/// (`WatchfaceOperation`), `service/devices/huawei/requests/SendWatchfaceOperation.java` and
/// `HuaweiWatchfaceManager.setWatchface`/`deleteWatchface` (both re-read `27/02` afterwards). The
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
/// Sources: `docs/data/README.md` ("Not ported"), Gadgetbridge request classes, and
/// `AGENTS.md` live-watch rules.
///
/// The one exception is [`EXPERIMENT_CONFIGURE`]: those rows (including `01/05` here) are allowed
/// only when the caller passes [`Experiment::CONFIGURE`] to [`is_allowed_with`]. [`EXPERIMENT_MAIN_DEVICE`]
/// is the second, for `01/3f` and `01/3e` and the phone-info exchange,
/// [`EXPERIMENT_DATASYNC_REPLY`] the third, for the `37/01` DataSync reply, and
/// [`EXPERIMENT_GB_INIT`] the fourth, for the rest of Gadgetbridge's init queue.
///
/// `1a/05` is **not** on this list: it is the account-submission row every authenticated intent
/// carries ([`ACCOUNT`]), the same one `pair` uses. The account *switch* (`1a/01`–`1a/04`,
/// `1a/06`) stays here.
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
    if direction == Direction::HostToWatch && deny_reason(service, command).is_some() {
        return false;
    }
    allowed_commands(intent)
        .any(|row| row.service == service && row.command == command && row.direction == direction)
}

/// Rows only the user-approved main-device experiment may send or accept.
///
/// Gadgetbridge's `initializeDynamicServices` queues `SendReverseCapabilitiesRequest` (`01/3f`,
/// `DeviceConfig.ReverseCapabilities`) and `SendSetUpDeviceStatusRequest` (`01/3e`,
/// `DeviceConfig.SetUpDeviceStatusRequest`) after capability discovery
/// (`service/devices/huawei/HuaweiSupportProvider.java:1059-1060`). The first is sent when expanded
/// bit 182 is set (`HuaweiState.supportsReverseCapabilities`), the second when bit 109 is set
/// (`HuaweiState.supportsMultiDevice`); the second declares this host the watch's main device
/// with relationship `1`.
///
/// This host normally sends neither. The user approved both for one experiment on 2026-11-23,
/// and the approval overrides the read-only policy for exactly these commands and their replies
/// (`docs/fit4-connection-flow.md`, "Main-device declaration (experiment, user-approved
/// 2026-11-23)"). The 2026-11-23 live run showed what follows the declaration: the watch starts
/// treating the host as its phone and asks for phone information with a watch-initiated `01/10`
/// (`DeviceConfig.PhoneInfo`), so the experiment also carries the `01/10` reply and the pushes
/// that arrive with it (`37/01`, `37/02`).
///
/// Nothing here is reachable through [`is_allowed`]; only [`is_allowed_with`] with
/// [`Experiment::MAIN_DEVICE`] grants these rows.
pub const EXPERIMENT_MAIN_DEVICE: &[PolicyRow] = &[
    row(
        0x01,
        0x3f,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge SendReverseCapabilitiesRequest",
    ),
    row(
        0x01,
        0x3e,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge SendSetUpDeviceStatusRequest relationship 1",
    ),
    row(
        0x01,
        0x10,
        HOST,
        "experiment 2026-11-23 (user-approved): the reply GetPhoneInfoRequest sends",
    ),
    row(
        0x01,
        0x3f,
        WATCH,
        "experiment 2026-11-23 (user-approved): 01/3f reply",
    ),
    row(
        0x01,
        0x3e,
        WATCH,
        "experiment 2026-11-23 (user-approved): 01/3e reply, skipped when it arrives late",
    ),
    row(
        0x01,
        0x10,
        WATCH,
        "experiment 2026-11-23 (user-approved): watch-initiated DeviceConfig.PhoneInfo request",
    ),
    row(
        0x37,
        0x02,
        WATCH,
        "experiment 2026-11-23 (user-approved): DataSync event pushed after the declaration",
    ),
];

/// Rows only the user-approved post-auth configure experiment may send.
///
/// Gadgetbridge queues `GetProductInformationRequest` (`01/07`), `SetTimeRequest` (`01/05`,
/// built from `DeviceConfig.TimeRequest` and `HuaweiUtil.getTimeAndZoneId`) and
/// `GetBatteryLevelRequest` (`01/08`) right after authentication and before capability discovery
/// (`service/devices/huawei/HuaweiSupportProvider.java:830-834`, the `initRequestQueue` of
/// `initializeDeviceConfigure`). This host normally sends none of them; `01/05` is on [`DENIED`]. The Fit 4
/// ends a data connection after about 26 s (timer) and the user approved one experiment on
/// 2026-11-23 to test whether the missing step is the reason
/// (`docs/fit4-connection-flow.md`, "Post-auth configure experiment").
///
/// Nothing here is reachable through [`is_allowed`]; only [`is_allowed_with`] with
/// [`Experiment::CONFIGURE`] grants these rows, and only host-to-watch.
pub const EXPERIMENT_CONFIGURE: &[PolicyRow] = &[
    row(
        0x01,
        0x07,
        HOST,
        "experiment 2026-11-23: Gadgetbridge initializeDeviceConfigure product information",
    ),
    row(
        0x01,
        0x05,
        HOST,
        "experiment 2026-11-23: Gadgetbridge initializeDeviceConfigure set time (user-approved once)",
    ),
    row(
        0x01,
        0x08,
        HOST,
        "experiment 2026-11-23: Gadgetbridge initializeDeviceConfigure battery level",
    ),
];

/// Rows only the user-approved DataSync config reply experiment may send.
///
/// The Fit 4 sends the same 214-byte `37/01` `DataSync.ConfigCommand` three times during fetch and
/// upload sessions, about five seconds apart, and ends the connection about 11.5 s after the third
/// copy (`docs/data/fit4-observed.md` quirk 13). This host skipped every copy
/// ([`IGNORABLE_UNSOLICITED`]); Gadgetbridge answers only a `featureManager` action-2 request
/// (`AsynchronousResponse.handleDataSyncCommands`, `HuaweiDataSyncFeatureManager.onConfigCommand`)
/// and this experiment lets the host answer the watch's copy the same way.
///
/// The user approved the reply on 2026-11-23, overriding this build's read-only policy for exactly
/// this command (`docs/fit4-connection-flow.md`, "DataSync config reply experiment"). The request
/// is a config **query**; the reply is either Gadgetbridge's feature answer or the generic success
/// acknowledgement, never a settings write. Only the host-to-watch row is here: the
/// watch-to-host copy is already accepted by every connecting intent as the skippable push above.
///
/// Nothing here is reachable through [`is_allowed`]; only [`is_allowed_with`] with
/// [`Experiment::DATASYNC_REPLY`] grants this row.
pub const EXPERIMENT_DATASYNC_REPLY: &[PolicyRow] = &[row(
    0x37,
    0x01,
    HOST,
    "experiment 2026-11-23 (user-approved): the answer to the watch's DataSync config request",
)];

/// Rows only the user-approved Gadgetbridge-init experiment may send or accept.
///
/// Gadgetbridge's `initializeDynamicServices` queues the rest of its init chain after the account
/// command (`service/devices/huawei/HuaweiSupportProvider.java:1055-1102`); this host normally
/// sends none of it. The user authorised one experiment on 2026-11-23 that sends the queue in
/// Gadgetbridge's order, gated exactly as Gadgetbridge gates each step
/// (`docs/fit4-connection-flow.md`, "Gadgetbridge init queue experiment").
///
/// Only the **reads** and the session/handshake steps are listed. Every settings write in that
/// queue (DND delete/add, lift-to-wake, wrist, rotate, notification state, wear-message push,
/// time zone, language, date format, activity reminder, TruSleep, sleep breath, fitness user info,
/// run pace, report thresholds, heart-rate zones, medium/strength threshold, fitness goal, OTA
/// auto-update, country code, ECG open, camera-remote setup, menstrual capability) is still
/// refused by [`DENIED`] or simply absent here, so the experiment cannot reach it.
///
/// `01/3f`, `01/3e`, `01/10` and `37/02` are the main-device declaration the experiment shares
/// with [`EXPERIMENT_MAIN_DEVICE`]: Gadgetbridge queues them in the middle of this chain, and a
/// watch that treats this host as its phone asks for phone information (`01/10`)
/// (`docs/data/fit4-observed.md` quirk 11).
///
/// Nothing here is reachable through [`is_allowed`]; only [`is_allowed_with`] with
/// [`Experiment::GB_INIT`] grants these rows.
pub const EXPERIMENT_GB_INIT: &[PolicyRow] = &[
    // 01/3C GetDualChannel: gated on expanded bit 56, which the Fit 4 does not set.
    row(
        0x01,
        0x3c,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetDualChannelRequest",
    ),
    row(
        0x01,
        0x3c,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 01/3c reply",
    ),
    // 1A/05 SendExtendedAccountRequest is not here: every authenticated intent carries it
    // ([`ACCOUNT`]), so the init chain does not widen it for `probe` or `diagnose`.
    // 01/31 GetSettingRelated: read.
    row(
        0x01,
        0x31,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetSettingRelatedRequest",
    ),
    row(
        0x01,
        0x31,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 01/31 reply",
    ),
    // 01/30 AcceptAgreements: records the three statements and their timestamp on the watch.
    row(
        0x01,
        0x30,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge AcceptAgreement.Request",
    ),
    row(
        0x01,
        0x30,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 01/30 reply",
    ),
    // 01/3F and 01/3E, the main-device declaration.
    row(
        0x01,
        0x3f,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge SendReverseCapabilitiesRequest",
    ),
    row(
        0x01,
        0x3e,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge SendSetUpDeviceStatusRequest relationship 1",
    ),
    row(
        0x01,
        0x3f,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 01/3f reply",
    ),
    row(
        0x01,
        0x3e,
        WATCH,
        "experiment 2026-11-23 (user-approved): a late 01/3e reply, skipped like a push",
    ),
    // 01/10, the phone-info answer the declaration triggers, and its watch-initiated request.
    row(
        0x01,
        0x10,
        HOST,
        "experiment 2026-11-23 (user-approved): the reply GetPhoneInfoRequest sends",
    ),
    row(
        0x01,
        0x10,
        WATCH,
        "experiment 2026-11-23 (user-approved): watch-initiated DeviceConfig.PhoneInfo request",
    ),
    row(
        0x37,
        0x02,
        WATCH,
        "experiment 2026-11-23 (user-approved): DataSync event pushed after the declaration",
    ),
    // 01/12 GetActivityType: read.
    row(
        0x01,
        0x12,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetActivityTypeRequest",
    ),
    row(
        0x01,
        0x12,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 01/12 reply",
    ),
    // 01/3D GetWearStatus: read.
    row(
        0x01,
        0x3d,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetWearStatusRequest",
    ),
    row(
        0x01,
        0x3d,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 01/3d reply",
    ),
    // 01/35 GetConnectStatus: tells the watch this host is connected.
    row(
        0x01,
        0x35,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetConnectStatusRequest (connected = 1)",
    ),
    row(
        0x01,
        0x35,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 01/35 reply",
    ),
    // 01/1D GetDndLiftWristType: a read of the DND/lift type, never a write.
    row(
        0x01,
        0x1d,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetDndLiftWristTypeRequest (read)",
    ),
    row(
        0x01,
        0x1d,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 01/1d reply",
    ),
    // 02/05 GetNotificationCapabilities and 02/02 GetNotificationConstraints: reads.
    row(
        0x02,
        0x05,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetNotificationCapabilitiesRequest",
    ),
    row(
        0x02,
        0x05,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 02/05 reply",
    ),
    row(
        0x02,
        0x02,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetNotificationConstraintsRequest",
    ),
    row(
        0x02,
        0x02,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 02/02 reply",
    ),
    // 27/01 watchface parameters, 2A/06 app parameters: reads.
    row(
        0x27,
        0x01,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetWatchfaceParams",
    ),
    row(
        0x27,
        0x01,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 27/01 reply",
    ),
    row(
        0x2a,
        0x06,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetAppInfoParams",
    ),
    row(
        0x2a,
        0x06,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 2a/06 reply",
    ),
    // 01/21 GetDefaultSwitch: read.
    row(
        0x01,
        0x21,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge SendGetDefaultSwitch (read)",
    ),
    row(
        0x01,
        0x21,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 01/21 reply",
    ),
    // 25/04 music parameters and 25/0D extended music parameters: reads.
    row(
        0x25,
        0x04,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetMusicInfoParams",
    ),
    row(
        0x25,
        0x04,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 25/04 reply",
    ),
    row(
        0x25,
        0x0d,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetExtendedMusicInfoParams",
    ),
    row(
        0x25,
        0x0d,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 25/0d reply",
    ),
    // 03/02 contact capacity: read.
    row(
        0x03,
        0x02,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetContactsCount",
    ),
    row(
        0x03,
        0x02,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 03/02 reply",
    ),
    // 09/15 OTA changelog: read.
    row(
        0x09,
        0x15,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetOTAChangeLog",
    ),
    row(
        0x09,
        0x15,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 09/15 reply",
    ),
    // 17/15 workout capability: read.
    row(
        0x17,
        0x15,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetWorkoutCapability",
    ),
    row(
        0x17,
        0x15,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 17/15 reply",
    ),
    // 08/03 event alarm list and 08/04 smart alarm list: reads.
    row(
        0x08,
        0x03,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetEventAlarmList",
    ),
    row(
        0x08,
        0x03,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 08/03 reply",
    ),
    row(
        0x08,
        0x04,
        HOST,
        "experiment 2026-11-23 (user-approved): Gadgetbridge GetSmartAlarmList",
    ),
    row(
        0x08,
        0x04,
        WATCH,
        "experiment 2026-11-23 (user-approved): the 08/04 reply",
    ),
];

/// Which reply the user-approved DataSync experiment sends to a watch `37/01`.
///
/// The CLI flag `--experiment-datasync-reply` selects it once per connection through
/// `huabridge_session::connect::ConnectOptions::with_experiment_datasync_reply`: `1` is
/// Gadgetbridge's behaviour (`Gadgetbridge`), `ack` also answers packages Gadgetbridge has no
/// callback for (`Ack`), and anything else keeps the old skip (`Off`).
/// `docs/fit4-connection-flow.md`, "DataSync config reply experiment".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DataSyncReply {
    /// No reply: every `37/01` stays an ignorable push (the default).
    #[default]
    Off,
    /// Answer as Gadgetbridge does: only a `featureManager` request with action `2` gets its
    /// feature answer, everything else stays unanswered.
    Gadgetbridge,
    /// Answer the `featureManager` case byte-for-byte and every other request with the generic
    /// success acknowledgement (`crate::codec::device::datasync_config_ack_payload`).
    Ack,
}

impl DataSyncReply {
    /// The flag value that selects [`Self::Gadgetbridge`].
    pub const FLAG_GADGETBRIDGE: &'static str = "1";
    /// The flag value that selects [`Self::Ack`].
    pub const FLAG_ACK: &'static str = "ack";

    /// Parses a CLI flag value; only the two documented values enable a reply.
    #[must_use]
    pub fn from_flag_value(value: &str) -> Self {
        match value.trim() {
            Self::FLAG_GADGETBRIDGE => Self::Gadgetbridge,
            Self::FLAG_ACK => Self::Ack,
            _ => Self::Off,
        }
    }

    /// True when no reply is sent.
    #[must_use]
    pub const fn is_off(self) -> bool {
        matches!(self, Self::Off)
    }

    /// Short name used by the `datasync config answered` debug line.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Gadgetbridge => "gadgetbridge",
            Self::Ack => "ack",
        }
    }
}

/// Which user-approved experiments a caller is running.
///
/// A flag set, because the experiments are independent and may be on together:
/// [`Self::CONFIGURE`] is `--experiment-configure`, [`Self::MAIN_DEVICE`] is
/// `--experiment-main-device`, [`Self::DATASYNC_REPLY`] is
/// `--experiment-datasync-reply` and [`Self::GB_INIT`] is `--experiment-gb-init`.
/// [`Self::OFF`] is the default everywhere; changing it needs an explicit decision and is
/// documented in `docs/fit4-connection-flow.md`. The account submission is not an experiment: it
/// is on for every authenticated connection (`--no-submit-account` only for diagnostics).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Experiment(u8);

impl Experiment {
    /// No experiment: the intent tables and the deny-list decide.
    pub const OFF: Self = Self(0);
    /// `--experiment-configure`: send Gadgetbridge's post-auth configure step.
    pub const CONFIGURE: Self = Self(1 << 0);
    /// `--experiment-main-device`: declare this host the watch's main device (`01/3f`,
    /// then `01/3e`), approved by the user on 2026-11-23.
    pub const MAIN_DEVICE: Self = Self(1 << 1);
    /// `--experiment-datasync-reply`: answer the watch's repeated `37/01` DataSync config
    /// request, approved by the user on 2026-11-23.
    pub const DATASYNC_REPLY: Self = Self(1 << 2);
    /// `--experiment-gb-init`: run the rest of Gadgetbridge's non-settings init queue,
    /// approved by the user on 2026-11-23.
    pub const GB_INIT: Self = Self(1 << 3);

    /// This set plus `other`.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// True when every experiment in `other` is in this set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// True when no experiment is enabled.
    #[must_use]
    pub const fn is_off(self) -> bool {
        self.0 == 0
    }

    /// True when this set permits the command in that direction.
    #[must_use]
    pub fn allows(self, service: u8, command: u8, direction: Direction) -> bool {
        let grants = |rows: &[PolicyRow]| {
            rows.iter().any(|row| {
                row.service == service && row.command == command && row.direction == direction
            })
        };
        (self.contains(Self::CONFIGURE) && grants(EXPERIMENT_CONFIGURE))
            || (self.contains(Self::MAIN_DEVICE) && grants(EXPERIMENT_MAIN_DEVICE))
            || (self.contains(Self::DATASYNC_REPLY) && grants(EXPERIMENT_DATASYNC_REPLY))
            || (self.contains(Self::GB_INIT) && grants(EXPERIMENT_GB_INIT))
    }
}

/// [`is_allowed`] plus the rows of an approved experiment.
///
/// The experiment is checked first, so [`EXPERIMENT_CONFIGURE`] rows work even when the deny-list
/// or the intent table would refuse them; every other command behaves exactly as [`is_allowed`].
#[must_use]
pub fn is_allowed_with(
    intent: Intent,
    service: u8,
    command: u8,
    direction: Direction,
    experiment: Experiment,
) -> bool {
    experiment.allows(service, command, direction)
        || is_allowed(intent, service, command, direction)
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
            push(IDENTITY);
            push(UPLOAD_MUSIC);
            push(PUSHES);
        }
        Intent::MusicManage => {
            push(AUTH_RECONNECT);
            push(CAPABILITIES);
            push(ACCOUNT);
            push(IDENTITY);
            push(MUSIC_MANAGE);
            push(PUSHES);
        }
        Intent::WatchfaceManage => {
            push(AUTH_RECONNECT);
            push(CAPABILITIES);
            push(ACCOUNT);
            push(IDENTITY);
            push(WATCHFACE_MANAGE);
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
        ];
        intents.extend(Area::ALL.into_iter().map(Intent::Fetch));
        intents
    }

    #[test]
    fn time_settings_reset_ota_and_uploads_are_refused_for_every_intent() {
        for intent in every_intent() {
            for &(service, command) in FORBIDDEN {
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
    fn the_configure_experiment_grants_only_its_three_host_commands() {
        let rows: Vec<(u8, u8)> = EXPERIMENT_CONFIGURE
            .iter()
            .map(|row| (row.service, row.command))
            .collect();
        assert_eq!(rows, vec![(0x01, 0x07), (0x01, 0x05), (0x01, 0x08)]);
        assert!(
            EXPERIMENT_CONFIGURE
                .iter()
                .all(|row| row.direction == Direction::HostToWatch),
            "the experiment never accepts a reply or a push"
        );

        for intent in every_intent() {
            // Off: exactly the old answer. Set-time is on the deny-list everywhere; 01/07 and
            // 01/08 stay allowed only where the intent's own table already had them.
            assert!(
                !is_allowed_with(intent, 0x01, 0x05, Direction::HostToWatch, Experiment::OFF),
                "intent {intent:?} allowed set-time with the experiment off"
            );
            assert!(
                !is_allowed(intent, 0x01, 0x05, Direction::HostToWatch),
                "set-time must stay denied by default"
            );
            assert_eq!(
                deny_reason(0x01, 0x05),
                Some("set time (DeviceConfig.TimeRequest)")
            );
            for command in [0x07_u8, 0x08] {
                assert_eq!(
                    is_allowed_with(
                        intent,
                        0x01,
                        command,
                        Direction::HostToWatch,
                        Experiment::OFF
                    ),
                    is_allowed(intent, 0x01, command, Direction::HostToWatch),
                    "intent {intent:?} changed 01/{command:02x} with the experiment off"
                );
            }

            // On: the three configure commands, in any intent, and nothing else new.
            for &(service, command) in &rows {
                assert!(
                    is_allowed_with(
                        intent,
                        service,
                        command,
                        Direction::HostToWatch,
                        Experiment::CONFIGURE
                    ),
                    "intent {intent:?} refused {service:02x}/{command:02x} with the experiment on"
                );
                assert!(
                    !Experiment::CONFIGURE.allows(service, command, Direction::WatchToHost),
                    "the experiment must not accept a {service:02x}/{command:02x} reply"
                );
            }
            for &(service, command) in FORBIDDEN {
                if rows.contains(&(service, command)) {
                    continue;
                }
                assert!(
                    !is_allowed_with(
                        intent,
                        service,
                        command,
                        Direction::HostToWatch,
                        Experiment::CONFIGURE
                    ),
                    "intent {intent:?} allowed {service:02x}/{command:02x} beyond the experiment"
                );
            }
            assert!(
                !is_allowed_with(
                    intent,
                    0x01,
                    0x09,
                    Direction::HostToWatch,
                    Experiment::CONFIGURE
                ),
                "the experiment opens three commands, not the whole device-config family"
            );
        }
    }

    #[test]
    fn the_main_device_experiment_grants_only_its_own_commands() {
        let host: Vec<(u8, u8)> = EXPERIMENT_MAIN_DEVICE
            .iter()
            .filter(|row| row.direction == Direction::HostToWatch)
            .map(|row| (row.service, row.command))
            .collect();
        assert_eq!(host, vec![(0x01, 0x3f), (0x01, 0x3e), (0x01, 0x10)]);
        let watch: Vec<(u8, u8)> = EXPERIMENT_MAIN_DEVICE
            .iter()
            .filter(|row| row.direction == Direction::WatchToHost)
            .map(|row| (row.service, row.command))
            .collect();
        assert_eq!(
            watch,
            vec![(0x01, 0x3f), (0x01, 0x3e), (0x01, 0x10), (0x37, 0x02)]
        );

        for intent in every_intent() {
            for command in [0x3e_u8, 0x3f, 0x10] {
                for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                    assert!(
                        !is_allowed_with(intent, 0x01, command, direction, Experiment::OFF),
                        "intent {intent:?} allowed 01/{command:02x} with the experiment off"
                    );
                    assert!(
                        !is_allowed(intent, 0x01, command, direction),
                        "01/{command:02x} must stay outside every intent table"
                    );
                    assert!(
                        is_allowed_with(intent, 0x01, command, direction, Experiment::MAIN_DEVICE),
                        "intent {intent:?} refused 01/{command:02x} with the experiment on"
                    );
                }
            }
            // The DataSync event push that follows the declaration is watch-to-host only.
            assert!(!is_allowed(intent, 0x37, 0x02, Direction::HostToWatch));
            assert!(!is_allowed_with(
                intent,
                0x37,
                0x02,
                Direction::HostToWatch,
                Experiment::MAIN_DEVICE
            ));
            assert!(!is_allowed_with(
                intent,
                0x37,
                0x02,
                Direction::WatchToHost,
                Experiment::OFF
            ));
            assert!(is_allowed_with(
                intent,
                0x37,
                0x02,
                Direction::WatchToHost,
                Experiment::MAIN_DEVICE
            ));
            // The two experiments are independent: main-device leaves the configure rows and every
            // other device-config command exactly as the intent tables had them.
            for command in [0x05_u8, 0x07, 0x08, 0x09, 0x31] {
                assert_eq!(
                    is_allowed_with(
                        intent,
                        0x01,
                        command,
                        Direction::HostToWatch,
                        Experiment::MAIN_DEVICE
                    ),
                    is_allowed(intent, 0x01, command, Direction::HostToWatch),
                    "intent {intent:?} changed 01/{command:02x} with main-device only"
                );
            }
            // Both together: each keeps its own rows.
            let both = Experiment::CONFIGURE.with(Experiment::MAIN_DEVICE);
            for (service, command) in [
                (0x01, 0x3f),
                (0x01, 0x3e),
                (0x01, 0x10),
                (0x01, 0x07),
                (0x01, 0x08),
            ] {
                assert!(is_allowed_with(
                    intent,
                    service,
                    command,
                    Direction::HostToWatch,
                    both
                ));
            }
            assert!(is_allowed_with(
                intent,
                0x01,
                0x05,
                Direction::HostToWatch,
                both
            ));
            assert!(!is_allowed_with(
                intent,
                0x01,
                0x09,
                Direction::HostToWatch,
                both
            ));
        }
    }

    #[test]
    fn the_experiment_set_combines_flags_and_stays_off_by_default() {
        assert_eq!(Experiment::default(), Experiment::OFF);
        assert!(Experiment::OFF.is_off());
        assert!(!Experiment::MAIN_DEVICE.is_off());
        assert_eq!(
            Experiment::CONFIGURE.with(Experiment::MAIN_DEVICE),
            Experiment::MAIN_DEVICE.with(Experiment::CONFIGURE)
        );
        assert!(
            Experiment::CONFIGURE
                .with(Experiment::MAIN_DEVICE)
                .contains(Experiment::MAIN_DEVICE)
        );
        assert!(!Experiment::CONFIGURE.contains(Experiment::MAIN_DEVICE));
        // Off grants nothing at all.
        for (service, command) in [(0x01, 0x3f), (0x01, 0x3e), (0x01, 0x07), (0x01, 0x05)] {
            for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                assert!(!Experiment::OFF.allows(service, command, direction));
            }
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
        // The watch drives every step; the client never sends its own chunk request, and it never
        // sends the device-error reply.
        assert!(!is_allowed(upload, 0x28, 0x05, Direction::HostToWatch));
        assert!(!is_allowed(upload, 0x28, 0x08, Direction::HostToWatch));
        // Reading music is not part of the write intent, and playback/write commands stay out.
        for (service, command) in [
            (0x25, 0x04),
            (0x25, 0x05),
            (0x25, 0x06),
            (0x25, 0x01),
            (0x27, 0x03),
        ] {
            assert!(
                !is_allowed(upload, service, command, Direction::HostToWatch),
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
                assert!(
                    !is_allowed_with(intent, 0x25, 0x08, direction, Experiment::OFF),
                    "intent {intent:?} must not use 25/08 with no experiment"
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
                "{operation} is not an operation Gadgetbridge defines"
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
        ]
        .into_iter()
        .chain(Area::ALL.into_iter().map(Intent::Fetch))
        {
            for [service, command] in IGNORABLE_UNSOLICITED {
                assert!(is_allowed(intent, service, command, Direction::WatchToHost));
            }
        }
        // The Swift session listed the first two; 0x37/0x01 was added after live runs.
        assert_eq!(
            IGNORABLE_UNSOLICITED,
            [[0x01, 0x3d], [0x37, 0x04], [0x37, 0x01]]
        );
    }

    #[test]
    fn the_datasync_reply_experiment_grants_only_the_config_command() {
        let host: Vec<(u8, u8)> = EXPERIMENT_DATASYNC_REPLY
            .iter()
            .filter(|row| row.direction == Direction::HostToWatch)
            .map(|row| (row.service, row.command))
            .collect();
        assert_eq!(host, vec![(0x37, 0x01)]);
        assert_eq!(EXPERIMENT_DATASYNC_REPLY.len(), 1);

        for intent in every_intent() {
            assert!(
                !is_allowed_with(intent, 0x37, 0x01, Direction::HostToWatch, Experiment::OFF),
                "intent {intent:?} allowed a 37/01 answer with the experiment off"
            );
            assert!(
                is_allowed_with(
                    intent,
                    0x37,
                    0x01,
                    Direction::HostToWatch,
                    Experiment::DATASYNC_REPLY
                ),
                "intent {intent:?} refused a 37/01 answer with the experiment on"
            );
            // The watch's own copy is an ignorable push, accepted with or without the experiment.
            if intent != Intent::Diagnose {
                assert!(is_allowed(intent, 0x37, 0x01, Direction::WatchToHost));
            }
            // The experiment opens exactly one command: no other DataSync command, and nothing in
            // another service, becomes reachable.
            for (service, command) in [
                (0x37, 0x02),
                (0x37, 0x04),
                (0x37, 0x05),
                (0x01, 0x05),
                (0x1a, 0x05),
                (0x28, 0x02),
            ] {
                for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                    assert_eq!(
                        is_allowed_with(
                            intent,
                            service,
                            command,
                            direction,
                            Experiment::DATASYNC_REPLY
                        ),
                        is_allowed(intent, service, command, direction),
                        "intent {intent:?} changed {service:02x}/{command:02x} with the reply experiment"
                    );
                }
            }
            // The three experiments stay independent and combine.
            let all = Experiment::CONFIGURE
                .with(Experiment::MAIN_DEVICE)
                .with(Experiment::DATASYNC_REPLY);
            assert!(is_allowed_with(
                intent,
                0x37,
                0x01,
                Direction::HostToWatch,
                all
            ));
            assert!(is_allowed_with(
                intent,
                0x01,
                0x10,
                Direction::HostToWatch,
                all
            ));
            assert!(is_allowed_with(
                intent,
                0x01,
                0x05,
                Direction::HostToWatch,
                all
            ));
        }
    }

    #[test]
    fn datasync_reply_parses_its_two_flag_values() {
        assert_eq!(
            DataSyncReply::from_flag_value("1"),
            DataSyncReply::Gadgetbridge
        );
        assert_eq!(
            DataSyncReply::from_flag_value(" 1\n"),
            DataSyncReply::Gadgetbridge
        );
        assert_eq!(DataSyncReply::from_flag_value("ack"), DataSyncReply::Ack);
        assert_eq!(DataSyncReply::from_flag_value(" ack\n"), DataSyncReply::Ack);
        for value in ["", "0", "true", "gadgetbridge", "ACK", "2"] {
            assert_eq!(
                DataSyncReply::from_flag_value(value),
                DataSyncReply::Off,
                "{value:?} must keep the experiment off"
            );
        }
        assert_eq!(DataSyncReply::default(), DataSyncReply::Off);
        assert!(DataSyncReply::Off.is_off());
        assert!(!DataSyncReply::Ack.is_off());
        assert_eq!(DataSyncReply::Gadgetbridge.name(), "gadgetbridge");
        assert_eq!(DataSyncReply::Ack.name(), "ack");
    }

    #[test]
    fn area_names_round_trip() {
        for area in Area::ALL {
            assert_eq!(Area::from_name(area.name()), Some(area));
        }
        assert_eq!(Area::from_name("all"), None);
    }

    /// The account submission is part of every authenticated intent, so turning any experiment on
    /// never changes whether `1a/05` is reachable.
    #[test]
    fn the_account_submission_is_not_an_experiment() {
        let every = Experiment::CONFIGURE
            .with(Experiment::MAIN_DEVICE)
            .with(Experiment::DATASYNC_REPLY)
            .with(Experiment::GB_INIT);
        for intent in every_intent() {
            for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                assert_eq!(
                    is_allowed_with(intent, 0x1a, 0x05, direction, every),
                    is_allowed(intent, 0x1a, 0x05, direction),
                    "intent {intent:?} changed 1a/05 with every experiment on"
                );
            }
            // 1a/05 is the submission, never the switch or the bind.
            for command in [0x01_u8, 0x02, 0x03, 0x04, 0x06] {
                for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                    assert!(
                        !is_allowed_with(intent, 0x1a, command, direction, every),
                        "intent {intent:?} allowed account command {command:02x} with every experiment on"
                    );
                }
            }
        }
    }

    /// The init-queue experiment: only reads and session steps, never a settings write.
    #[test]
    fn the_gb_init_experiment_grants_reads_and_the_declaration_only() {
        let host: Vec<(u8, u8)> = EXPERIMENT_GB_INIT
            .iter()
            .filter(|row| row.direction == Direction::HostToWatch)
            .map(|row| (row.service, row.command))
            .collect();
        assert_eq!(
            host,
            vec![
                (0x01, 0x3c),
                (0x01, 0x31),
                (0x01, 0x30),
                (0x01, 0x3f),
                (0x01, 0x3e),
                (0x01, 0x10),
                (0x01, 0x12),
                (0x01, 0x3d),
                (0x01, 0x35),
                (0x01, 0x1d),
                (0x02, 0x05),
                (0x02, 0x02),
                (0x27, 0x01),
                (0x2a, 0x06),
                (0x01, 0x21),
                (0x25, 0x04),
                (0x25, 0x0d),
                (0x03, 0x02),
                (0x09, 0x15),
                (0x17, 0x15),
                (0x08, 0x03),
                (0x08, 0x04),
            ],
            "the queue keeps Gadgetbridge's order"
        );

        for intent in every_intent() {
            for &(service, command) in &host {
                assert_eq!(
                    is_allowed_with(
                        intent,
                        service,
                        command,
                        Direction::HostToWatch,
                        Experiment::OFF
                    ),
                    is_allowed(intent, service, command, Direction::HostToWatch),
                    "intent {intent:?} changed {service:02x}/{command:02x} with the experiment off"
                );
                assert!(
                    is_allowed_with(
                        intent,
                        service,
                        command,
                        Direction::HostToWatch,
                        Experiment::GB_INIT
                    ),
                    "intent {intent:?} refused {service:02x}/{command:02x} with the experiment on"
                );
            }
            // The settings writes Gadgetbridge's queue also contains stay refused.
            for (service, command) in [
                (0x01, 0x04), // date format
                (0x01, 0x05), // set time (the configure experiment's, not this one)
                (0x01, 0x09), // activate on lift
                (0x01, 0x0a), // DND state query
                (0x01, 0x0b), // DND delete
                (0x01, 0x0c), // DND add
                (0x01, 0x0d), // factory reset
                (0x01, 0x1a), // wear location
                (0x01, 0x1b), // navigate on rotate
                (0x01, 0x2a), // camera-remote setup
                (0x01, 0x32), // time zone
                (0x02, 0x04), // notification state
                (0x02, 0x08), // wear-message push
                (0x07, 0x01), // fitness goal
                (0x07, 0x02), // fitness user info
                (0x07, 0x07), // activity reminder
                (0x07, 0x0e), // device report threshold
                (0x07, 0x13), // heart-rate zones
                (0x07, 0x16), // TruSleep
                (0x07, 0x21), // extended heart-rate zones
                (0x07, 0x28), // run-pace config
                (0x07, 0x29), // medium-to-strength threshold
                (0x09, 0x0c), // OTA auto update
                (0x0c, 0x01), // language
                (0x17, 0x17), // workout heart-rate capability
                (0x1a, 0x0a), // country code
                (0x23, 0x10), // ECG open
                (0x2d, 0x01), // sleep breath
                (0x32, 0x05), // menstrual capability
            ] {
                for direction in [Direction::HostToWatch, Direction::WatchToHost] {
                    assert_eq!(
                        is_allowed_with(intent, service, command, direction, Experiment::GB_INIT),
                        is_allowed(intent, service, command, direction),
                        "intent {intent:?} changed settings command {service:02x}/{command:02x} with the init experiment"
                    );
                }
            }
            // 01/05 stays on the deny-list even with every experiment but CONFIGURE.
            assert!(!is_allowed_with(
                intent,
                0x01,
                0x05,
                Direction::HostToWatch,
                Experiment::GB_INIT
            ));
        }
    }

    /// The init experiment carries the declaration, so a main-device session and a GB-init session
    /// agree on the rows they need.
    #[test]
    fn the_gb_init_experiment_includes_the_main_device_declaration() {
        for (service, command) in [(0x01, 0x3f), (0x01, 0x3e), (0x01, 0x10), (0x37, 0x02)] {
            assert!(
                EXPERIMENT_MAIN_DEVICE
                    .iter()
                    .any(|row| { row.service == service && row.command == command }),
                "the declaration table lost {service:02x}/{command:02x}"
            );
            assert!(
                EXPERIMENT_GB_INIT
                    .iter()
                    .any(|row| { row.service == service && row.command == command }),
                "the init table is missing {service:02x}/{command:02x}"
            );
        }
    }

    /// All four switches are independent and combine.
    #[test]
    fn every_experiment_combines_with_every_other() {
        let all = Experiment::CONFIGURE
            .with(Experiment::MAIN_DEVICE)
            .with(Experiment::DATASYNC_REPLY)
            .with(Experiment::GB_INIT);
        for flag in [
            Experiment::CONFIGURE,
            Experiment::MAIN_DEVICE,
            Experiment::DATASYNC_REPLY,
            Experiment::GB_INIT,
        ] {
            assert!(all.contains(flag));
            assert!(!flag.is_off());
            assert_ne!(flag, Experiment::OFF);
        }
        for intent in every_intent() {
            assert!(is_allowed_with(
                intent,
                0x37,
                0x01,
                Direction::HostToWatch,
                all
            ));
            assert!(is_allowed_with(
                intent,
                0x08,
                0x03,
                Direction::HostToWatch,
                all
            ));
            // The account submission belongs to the authenticated intents only; no experiment
            // widens it to `probe` or `diagnose`.
            assert_eq!(
                is_allowed_with(intent, 0x1a, 0x05, Direction::HostToWatch, all),
                matches!(
                    intent,
                    Intent::Pair
                        | Intent::UploadMusic
                        | Intent::MusicManage
                        | Intent::WatchfaceManage
                        | Intent::Fetch(_)
                ),
                "intent {intent:?} changed the account submission with every experiment on"
            );
        }
    }
}

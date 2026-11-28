//! Request/response engine wiring auth peers and area responders. Lane S3.
//!
//! One [`SimWatch`] is one virtual watch on one byte link. It decodes frames at the
//! negotiated slice size, runs the HiChain classic peer for the handshake commands, then opens the
//! transaction envelope with the peer's session key and dispatches each decrypted request to the
//! area responders (lane S2a/S2b). Replies are sealed when the request was sealed, and the
//! documented unsolicited pushes travel in the same batch as the reply they follow
//! (`docs/fit4-connection-flow.md`, "Unsolicited pushes arrive in the same read batch").
//!
//! Every host-to-watch command passes `huabridge_proto::policy::is_allowed` first. A refused command
//! is recorded in [`SimWatch::violations`] and closes the link, which is what the tests in the
//! other crates assert against.
//!
//! The engine is deliberately synchronous: it consumes bytes and returns the bytes to write. The
//! async shells around it live in [`crate::transport`] and in `huabridge-sim-helper`.

use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, Utc};
use rand::SeedableRng;
use rand_chacha::ChaCha20Rng;
use thiserror::Error;

use huabridge_proto::ProtoError;
use huabridge_proto::crypto::envelope::{EnvelopeCipher, EnvelopeError, is_encrypted_envelope};
use huabridge_proto::crypto::pin::Pin;
use huabridge_proto::crypto::random::SeededRandom;
use huabridge_proto::frame::{FrameDecoder, encode as encode_frames};
use huabridge_proto::message::Message;
use huabridge_proto::policy::{self, Area, Direction, Intent};
use huabridge_proto::tlv::{Tlv, TlvField};

use crate::areas::{
    self,
    activity::ActivityResponder,
    capabilities::CapabilitiesResponder,
    device::DeviceResponder,
    files::FilesResponder,
    other::{self, OtherResponder},
    p2p::P2pResponder,
    sleep::SleepResponder,
    workouts::WorkoutsResponder,
};
use crate::auth::SessionCredential;
use crate::auth::hichain_classic::{HiChainClassicConfig, HiChainClassicPeer};
use crate::dataset::SimDataset;
use crate::replay::ReplayStore;
use crate::{AuthPeer, PeerState, Responder, Scenario, SessionKey, SimContext, SimError, SimModel};

/// Seed every repeatable run uses unless the caller overrides it.
pub const DEFAULT_SEED: u64 = 0x5eed_f17a;
/// Wall clock every repeatable run uses unless the caller overrides it:
/// 2023-11-14T22:13:20Z.
pub const DEFAULT_NOW_EPOCH: i64 = 1_700_000_000;
/// PIN the `first-bind` and `bad-proof` scenarios display. Obviously fake.
pub const DEFAULT_PIN: &[u8] = b"123456";
/// Verified `authToken` the bound scenarios accept. Obviously fake.
pub const DEFAULT_STORED_TOKEN: [u8; 32] = [0x5a; 32];
/// Cut-out point for the `drop-mid-file` scenario: half the first file's size.
const DROP_FRACTION_DENOMINATOR: u32 = 2;
/// Service of the account command, answered by the engine rather than an area responder.
const ACCOUNT_SERVICE: u8 = 0x1a;
/// Command of the account command (`docs/fit4-connection-flow.md` step 8).
const ACCOUNT_COMMAND: u8 = 0x05;
/// Service of the music upload (`28`).
const UPLOAD_SERVICE: u8 = 0x28;
/// `28/02` file info.
const FILE_INFO: u8 = 0x02;
/// `28/05` next-chunk request.
const NEXT_CHUNK: u8 = 0x05;
/// `28/06` chunk payload.
const UPLOAD_CHUNK_COMMAND: u8 = 0x06;
/// Service of the music metadata exchange (`25`).
const MUSIC_SERVICE: u8 = 0x25;
/// `25/09` track metadata request.
const MUSIC_FILE_INFO: u8 = 0x09;
/// `01/10` PhoneInfo: the watch-initiated request that follows the main-device declaration.
const PHONE_INFO_COMMAND: u8 = 0x10;
/// `37/02` DataSync event push, one of the messages that follows the declaration.
const DATASYNC_EVENT_COMMAND: u8 = 0x02;
/// Service of the DataSync family (`DataSync.id`).
pub const DATASYNC_SERVICE: u8 = 0x37;
/// Command of `DataSync.ConfigCommand`, the config request the Fit 4 repeats.
pub const DATASYNC_CONFIG_COMMAND: u8 = 0x01;

/// Relationship byte that means "main device" in `01/3e` (`SendSetUpDeviceStatusRequest.java:45`).
const MAIN_DEVICE_RELATIONSHIP: u8 = 1;

/// Service of the unsolicited push the virtual watch injects during a music upload: DataSync.
pub const UPLOAD_PUSH_SERVICE: u8 = DATASYNC_SERVICE;
/// Command of that push: `DataSync.ConfigCommand`, watch-initiated.
pub const UPLOAD_PUSH_COMMAND: u8 = DATASYNC_CONFIG_COMMAND;
/// Dummy body of the injected push.
///
/// The Fit 4's `37/01` body was never captured and `docs/data/fit4-observed.md` records no payload
/// details, so the client must ignore the bytes. One empty TLV field keeps it well formed.
pub const UPLOAD_PUSH_PAYLOAD: [u8; 2] = [0x01, 0x00];

/// Source package of the synthetic DataSync config request. Obviously fake.
const DATASYNC_REQUEST_SOURCE: &str = "hw.example.datasync";
/// Destination package of the synthetic request. Obviously fake.
const DATASYNC_REQUEST_DESTINATION: &str = "hw.example.watch";
/// Config id of the synthetic request. Obviously fake.
const DATASYNC_REQUEST_CONFIG_ID: i32 = 900_000_001;
/// Action of the synthetic request: the query action Gadgetbridge's callbacks check.
const DATASYNC_REQUEST_ACTION: u8 = 2;
/// Data length that makes the whole request 214 bytes, the live request's size class.
const DATASYNC_REQUEST_DATA_LEN: usize = 157;

/// Builds the synthetic `37/01` config request the [`DataSyncConfigModel`] repeats.
///
/// The live request's body was never captured, so only its size (214 bytes) and the fact that it
/// carries a `83`/`84` config item are modelled; the package names, id and data are synthetic and
/// the data bytes are never logged. Total: `01` 21 B + `02` 18 B + `83` 175 B = 214 B.
fn datasync_config_request_payload() -> Vec<u8> {
    let data: Vec<u8> = (0..DATASYNC_REQUEST_DATA_LEN)
        .map(|index| index as u8)
        .collect();
    let item = Tlv::encode(&[
        TlvField::new(0x05, DATASYNC_REQUEST_CONFIG_ID.to_be_bytes().to_vec()),
        TlvField::new(0x06, vec![DATASYNC_REQUEST_ACTION]),
        TlvField::new(0x07, data),
    ]);
    Tlv::encode(&[
        TlvField::new(0x01, DATASYNC_REQUEST_SOURCE.as_bytes().to_vec()),
        TlvField::new(0x02, DATASYNC_REQUEST_DESTINATION.as_bytes().to_vec()),
        TlvField::new(0x83, Tlv::encode(&[TlvField::new(0x84, item)])),
    ])
}

/// Where a virtual watch ends an upload connection.
///
/// Mimics the Fit 4's live cut-off (2026-11-22): after this point the watch answers the host with a
/// burst of plaintext `28/06` frames carrying only a `7f` code, and then nothing. The connection is
/// not closed; the host has to notice and reconnect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadCutoff {
    /// Answer the `28/04` consult, then cut instead of asking for the first chunk.
    ///
    /// The connection stores no bytes, which is what a no-progress test needs.
    BeforeFirstChunk,
    /// Accept this many bytes on one connection, then cut.
    ///
    /// Like the Fit 4's 26 s limit, the allowance is per connection: a resumed connection may
    /// carry this many bytes again.
    AfterBytes(u32),
}

/// What a virtual watch does with a `28/02` for a file an earlier connection left unfinished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadResumeMode {
    /// Keep the stored bytes: the next `28/04`/`28/05` continue at that offset.
    Continue,
    /// Forget them: the next upload starts at zero.
    Restart,
    /// Refuse the second announcement with `140008` (file already exists).
    Refuse,
}

/// Models the main-device hypothesis of lane MD (2026-11-23).
///
/// Gadgetbridge declares the host the watch's main device after capability discovery
/// (`SendReverseCapabilitiesRequest` `01/3f` when expanded bit 182 is set,
/// `SendSetUpDeviceStatusRequest` `01/3e` with relationship `1` when bit 109 is set), while the
/// Fit 4 ends every connection about 26 s after it opens (`docs/data/fit4-observed.md` quirk 8).
/// This model advertises those two bits so a client may send the two commands — the engine's
/// policy only accepts them when this model is armed — and, when asked, models the 2026-11-23 live
/// follow-up: the watch treats the host as its phone, asks for phone information (`01/10`) and
/// ends the session if the host never answers.
///
/// Off by default: the exported fixtures describe the observed watch without bits 109/182, so
/// arming this changes `01/37` as well as the policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainDeviceModel {
    /// Advertise expanded bit 182, so the client may send `01/3f`.
    pub reverse_capabilities: bool,
    /// Advertise expanded bit 109, so the client may send `01/3e`.
    pub multi_device: bool,
    /// End an upload after this many accepted bytes on one connection unless a `01/3e` with
    /// relationship `1` arrived on that connection before the cut.
    ///
    /// The real limit is the 26 s timer, which a synchronous engine cannot measure; the byte
    /// window reuses [`UploadCutoff::AfterBytes`]'s machinery and keeps the tests fast.
    pub upload_window: Option<u32>,
    /// What the watch sends right after `01/3e` relationship `1`, if anything (`01/10`, `37/01`,
    /// `37/02`).
    pub phone_info: Option<PhoneInfoFault>,
    /// Host messages the watch accepts after asking for phone info before it ends the connection
    /// when none of them was the `01/10` answer.
    ///
    /// A synchronous engine cannot measure the live grace period, so this counts messages. One is
    /// the command the host had already sent when the request arrived; anything after that must
    /// be the answer.
    pub phone_info_grace: u32,
}

/// What the virtual watch does with a `37/01` DataSync config request it sends itself.
///
/// Six live upload traces (2026-11-22/23) show the Fit 4 sending the same 214-byte `37/01` three
/// times about 5 s apart and ending the connection about 11.5 s after the third copy
/// (`docs/data/fit4-observed.md` quirk 13). This model sends a synthetic config request at three
/// points of a connection, stops repeating it as soon as the host answers, and ends the connection
/// when no answer came. Off by default: the exported fixtures keep describing the observed watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataSyncConfigModel {
    /// Post-authentication host commands served before copies 1, 2 and 3.
    pub points: [u32; 3],
    /// Host commands the watch accepts after the third unanswered copy before it closes.
    pub grace: u32,
    /// Ends an upload after this many bytes on one connection unless the request was answered.
    pub upload_window: Option<u32>,
}

impl DataSyncConfigModel {
    /// The live shape with no byte window: three copies, then a close one command later.
    ///
    /// The real points are times, which a synchronous engine cannot measure; the defaults land the
    /// copies in an upload's announcement/first chunks and in a long area read.
    pub const FIT4: Self = Self {
        points: [9, 13, 17],
        grace: 1,
        upload_window: None,
    };

    /// A model whose three copies go out after the given served-command counts.
    #[must_use]
    pub const fn at(points: [u32; 3], grace: u32) -> Self {
        Self {
            points,
            grace,
            upload_window: None,
        }
    }

    /// Ends an upload after `bytes` accepted bytes on one connection unless the request was
    /// answered, like the live 26 s timer but counted in bytes.
    #[must_use]
    pub const fn with_upload_window(mut self, bytes: u32) -> Self {
        self.upload_window = Some(bytes);
        self
    }
}

/// What the virtual watch asks for after the main-device declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneInfoFault {
    /// A `01/10` request listing these tag ids with empty values, then `37/01` and `37/02`
    /// pushes; the host must answer or the connection ends.
    Request(&'static [u8]),
    /// An ack-only `01/10` (`7f = 0x000186A0`): the host must stay silent.
    Acknowledge,
}

/// Tags the virtual watch asks about: manufacturer, model, Android version, a skipped tag, app
/// version, OS platform version, a skipped tag and phone capability.
pub const PHONE_INFO_TAGS: [u8; 8] = [0x02, 0x00, 0x04, 0x08, 0x0f, 0x11, 0x15, 0x16];

impl MainDeviceModel {
    /// The watch the live read on 2026-11-23 showed: both bits set, no session limit, and the
    /// phone-info request that followed the declaration.
    pub const FIT4: Self = Self {
        reverse_capabilities: true,
        multi_device: true,
        upload_window: None,
        phone_info: Some(PhoneInfoFault::Request(&PHONE_INFO_TAGS)),
        phone_info_grace: 1,
    };

    /// Stops advertising bit 109, so the client may not declare itself.
    #[must_use]
    pub const fn without_multi_device(mut self) -> Self {
        self.multi_device = false;
        self
    }

    /// Stops advertising bit 182, so the client may not send reverse capabilities.
    #[must_use]
    pub const fn without_reverse_capabilities(mut self) -> Self {
        self.reverse_capabilities = false;
        self
    }

    /// Sends nothing after the declaration.
    #[must_use]
    pub const fn without_phone_info(mut self) -> Self {
        self.phone_info = None;
        self
    }

    /// Sends an ack-only `01/10` after the declaration instead of a tag request.
    #[must_use]
    pub const fn with_phone_info_ack(mut self) -> Self {
        self.phone_info = Some(PhoneInfoFault::Acknowledge);
        self
    }

    /// Sets how many host messages may pass before an unanswered `01/10` ends the connection.
    #[must_use]
    pub const fn with_phone_info_grace(mut self, messages: u32) -> Self {
        self.phone_info_grace = messages;
        self
    }

    /// Ends an upload connection after `bytes` accepted bytes unless the declaration arrived.
    #[must_use]
    pub const fn with_upload_window(mut self, bytes: u32) -> Self {
        self.upload_window = Some(bytes);
        self
    }
}

/// One unanswered `01/10` the virtual watch is waiting for.
#[derive(Debug, Clone, Copy)]
struct PhoneInfoWait {
    grace: u32,
    seen: u32,
}

/// The `01/10` answer a connection received, for the main-device experiment's tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneInfoAnswer {
    /// The plaintext TLV body the host sent.
    pub payload: Vec<u8>,
}

/// The `01/3e` declaration one connection received, for the main-device experiment's tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    /// Tag `01`: `1` is main device, `2` secondary (Gadgetbridge hardcodes `1`).
    pub relationship: u8,
    /// Tag `02`: the name the host sent, decoded as UTF-8.
    pub name: String,
}

/// One `37/01` answer the host sent, for the DataSync reply experiment's tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSyncAnswer {
    /// The decrypted TLV body the host sent.
    pub payload: Vec<u8>,
}

/// The watch's state for the DataSync config request it repeats.
#[derive(Debug, Clone, Copy)]
struct DataSyncWait {
    /// Copies sent on this connection.
    sent: u32,
    /// Served-command count when the last (third) copy went out.
    since: Option<u32>,
}

/// Bytes one cut connection left on the virtual watch, shared by every watch a test starts.
///
/// A fresh [`SimTransport`](crate::transport::SimTransport) builds a fresh [`SimWatch`], so a test
/// that reconnects hands the same carry to both configs; the second watch then behaves like the
/// real one, which remembers a partial upload across connections.
#[derive(Clone, Default)]
pub struct UploadCarry {
    stored: Arc<Mutex<Option<CarriedUpload>>>,
}

/// One partial upload kept between connections.
#[derive(Debug, Clone)]
pub(crate) struct CarriedUpload {
    /// File name announced in `28/02`.
    pub(crate) file_name: String,
    /// Declared size from `28/02`.
    pub(crate) declared_size: u32,
    /// Bytes the watch accepted before the cut.
    pub(crate) bytes: Vec<u8>,
}

impl std::fmt::Debug for UploadCarry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let guard = self.lock();
        match guard.as_ref() {
            Some(upload) => formatter
                .debug_struct("UploadCarry")
                .field("file_name", &upload.file_name)
                .field("declared_size", &upload.declared_size)
                .field("stored_bytes", &upload.bytes.len())
                .finish(),
            None => formatter.write_str("UploadCarry(empty)"),
        }
    }
}

impl UploadCarry {
    /// An empty carry: the first connection has nothing to continue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Option<CarriedUpload>> {
        self.stored
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Bytes the watch kept from the last cut connection, when it kept any.
    #[must_use]
    pub fn stored_bytes(&self) -> Option<usize> {
        self.lock().as_ref().map(|upload| upload.bytes.len())
    }

    /// File name of the kept upload, when there is one.
    #[must_use]
    pub fn stored_file_name(&self) -> Option<String> {
        self.lock().as_ref().map(|upload| upload.file_name.clone())
    }

    /// The kept bytes when they belong to this file, as `28/02` announces it.
    pub(crate) fn matching(&self, file_name: &str, declared_size: u32) -> Option<Vec<u8>> {
        self.lock().as_ref().and_then(|upload| {
            (upload.file_name == file_name && upload.declared_size == declared_size)
                .then(|| upload.bytes.clone())
        })
    }

    /// Records the bytes a cut connection leaves behind.
    pub(crate) fn store(&self, file_name: &str, declared_size: u32, bytes: Vec<u8>) {
        *self.lock() = Some(CarriedUpload {
            file_name: file_name.to_owned(),
            declared_size,
            bytes,
        });
    }

    /// Drops the kept upload, for a restart or a finished file.
    pub(crate) fn clear(&self) {
        *self.lock() = None;
    }
}

/// The unsolicited DataSync pushes a watch interleaves with its handshake replies.
///
/// The Fit 4 starts sending `37/01`/`37/02` from the connection start once it treats this host as
/// its phone, before the session key exists (`docs/data/fit4-observed.md` quirk 14). The pushes are
/// sealed for a key the host does not hold yet, so they can only be recognised by their envelope
/// marker and skipped. Off by default, so every other scenario and the fixture export stay
/// byte-identical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthPushes {
    /// `37/01` DataSync config copies in every handshake reply batch.
    pub config: u32,
    /// `37/02` DataSync event copies in every handshake reply batch.
    pub event: u32,
}

impl AuthPushes {
    /// One copy of each push per handshake step, the shape the 2026-11-23 run saw.
    pub const FIT4: Self = Self {
        config: 1,
        event: 1,
    };

    /// A flood: more pushes per batch than a client may skip, so the session must stop safely.
    pub const FLOOD: Self = Self {
        config: 70,
        event: 0,
    };
}

/// Builds one encrypted-looking DataSync push.
///
/// The body is a well-formed transaction envelope (`7c` marker `01`, a 12-byte IV, ciphertext) whose
/// ciphertext no client key can open. The bytes are synthetic and deterministic: the real pushes
/// were sealed for the watch's phone key and their body was never captured.
fn auth_push_payload(command: u8, seed: u64) -> Vec<u8> {
    let length = if command == DATASYNC_EVENT_COMMAND {
        96
    } else {
        128
    };
    let ciphertext: Vec<u8> = (0..length)
        .map(|index| {
            let mixed = seed
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .wrapping_add(u64::try_from(index).unwrap_or(0));
            (mixed >> 8) as u8
        })
        .collect();
    let iv: Vec<u8> = (0..12_u8)
        .map(|index| index.wrapping_add(command))
        .collect();
    Tlv::encode(&[
        TlvField::new(0x7c, vec![0x01]),
        TlvField::new(0x7d, iv),
        TlvField::new(0x7e, ciphertext),
    ])
}

/// How a virtual watch resumes an upload, and where it keeps the bytes between connections.
#[derive(Debug, Clone)]
pub struct UploadResume {
    /// What a second `28/02` does.
    pub mode: UploadResumeMode,
    /// Bytes the watch keeps when a connection is cut.
    pub carry: UploadCarry,
}

impl UploadResume {
    /// Builds one resume behaviour over a fresh carry.
    #[must_use]
    pub fn new(mode: UploadResumeMode) -> Self {
        Self {
            mode,
            carry: UploadCarry::new(),
        }
    }
}

/// When a virtual watch asks for the uploaded track's title and artist (`25/09`).
///
/// The 2026-11-23 live upload completed its transfer, and the host closed the connection right
/// after acknowledging `28/07`; **no `25/09` ever arrived** and the watch stored the file under its
/// own UUID name with that name as title and no artist (`docs/data/music-upload.md`, "Track
/// metadata"). Gadgetbridge answers a `25/09` at any point because its connection stays open and
/// its music manager keeps `currentMusicInfo` after the file upload state is cleared, so both
/// orders are possible; the model starts with the observed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MusicMetadataTiming {
    /// After the host acknowledged the completed file (`28/07`), the live default.
    #[default]
    AfterCompletion,
    /// Between the file hash (`28/03`) and the upload consult (`28/04`).
    BeforeCompletion,
    /// Never, so the watch stores the track with its own defaults.
    Never,
}

/// What a virtual watch calls the file it stored, which it reports in `25/09` tag `02`.
///
/// Gadgetbridge sends the original display name in `28/02` and matches the request's name against
/// exactly that (`HuaweiMusicManager.uploadMusicInfo`). The Fit 4 renamed the uploaded file to a
/// UUID (`fetch music` on 2026-11-23 listed `file = <uuid>.mp3`), so a watch can report a name the
/// host never sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MusicStoredName {
    /// The name the host sent in `28/02`.
    Announced,
    /// The watch's own UUID name, the live observation.
    #[default]
    Uuid,
}

/// Where the virtual watch injects its unsolicited `37/01` upload pushes.
///
/// Mirrors the points a real Fit 4 was seen pushing at during a long session: while the host waits
/// for a reply, after the file announcement, between chunks and before the metadata request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadPushPoint {
    /// Before the `28/02` acknowledgement, so the host reads it while waiting for that reply.
    BeforeFileInfoAck,
    /// After the `28/02` acknowledgement, in the same batch as the `28/03` file-id request.
    AfterFileInfo,
    /// Before every `28/05` chunk request, between two chunks.
    BetweenChunks,
    /// Immediately before the `25/09` metadata request.
    BeforeMetadata,
}

/// The unsolicited upload pushes a watch injects: where, and how many each time.
///
/// Follows the `drop-mid-file` fault pattern: [`SimConfig`] carries the option and the engine
/// applies it to the reply batch. The default is no push, so every other scenario and the fixture
/// export stay byte-identical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadPushes {
    /// Point in the upload where the pushes are injected.
    pub point: UploadPushPoint,
    /// Pushes per injection; a value above the client's skip limit is a flood.
    pub count: u32,
}

/// Handshake commands the HiChain classic peer answers on service `0x01`.
const AUTH_COMMANDS: [u8; 8] = [0x01, 0x0e, 0x0f, 0x13, 0x16, 0x28, 0x2c, 0x33];

/// One command the engine refused because the policy does not allow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Violation {
    /// Service of the refused command.
    pub service: u8,
    /// Command that was refused.
    pub command: u8,
}

impl Violation {
    /// Records one refused host-to-watch command.
    #[must_use]
    pub fn new(service: u8, command: u8) -> Self {
        Self { service, command }
    }
}

/// Configuration for one virtual watch.
#[derive(Clone)]
pub struct SimConfig {
    /// Watch model to play.
    ///
    /// [`SimModel::WatchFit4`] is the verified default and keeps every exported fixture
    /// byte-identical. [`SimModel::MagicWatch2`] changes the identity, LinkParams support type,
    /// capability map, dataset size and transaction encryption. Use [`SimConfig::with_model`] so
    /// the link parameters change with the model.
    pub model: SimModel,
    /// Behaviour to play.
    pub scenario: Scenario,
    /// Seed for every random stream the watch owns.
    pub seed: u64,
    /// Simulated wall clock.
    pub now: DateTime<Utc>,
    /// Intent the policy is checked against.
    ///
    /// `Some(intent)` is strict: only commands that intent may send are served, so a test can
    /// prove the engine refuses what a `probe` or one `fetch` area must never send. `None` accepts
    /// everything any documented intent may send, which is what the CLI's `--sim` mode and the
    /// conformance export use.
    pub intent: Option<Intent>,
    /// PIN the watch displays in the binding scenarios.
    pub pin: Vec<u8>,
    /// Verified `authToken` the bound scenarios hold.
    pub stored_token: [u8; 32],
    /// Link reply the watch reports from `01/01`, including the negotiated slice size.
    pub link_parameters: crate::auth::LinkParametersReply,
    /// Raw files from one local `fetch` run to serve instead of the generated ones (lane R).
    ///
    /// When set, the run's `since`/`until` window also replaces [`SimConfig::now`] so the
    /// generated areas are dated like the replayed capture.
    pub replay: Option<Arc<ReplayStore>>,
    /// Unsolicited `37/01` pushes injected during a music upload; `None` sends none.
    pub upload_pushes: Option<UploadPushes>,
    /// Ends an upload connection the way the Fit 4 does; `None` serves the whole file.
    pub upload_cutoff: Option<UploadCutoff>,
    /// How a second `28/02` for a cut upload is answered; `None` behaves like a watch that
    /// forgot the partial file.
    pub upload_resume: Option<UploadResume>,
    /// When the watch asks for the uploaded track's metadata (`25/09`).
    ///
    /// [MusicMetadataTiming::AfterCompletion] is the 2026-11-23 live observation; a test that wants
    /// the request before the consult or not at all sets the other values
    /// (`docs/data/music-upload.md`, "Track metadata").
    pub music_metadata_timing: MusicMetadataTiming,
    /// What the watch calls the file it stored, and reports in `25/09` tag `02`.
    ///
    /// [MusicStoredName::Uuid] is the live observation: the Fit 4 stored the track under its own
    /// UUID name, not the name the host announced.
    pub music_stored_name: MusicStoredName,
    /// The stored library `25/04`, `25/05` and `25/06` report.
    ///
    /// The default is the observed empty Fit 4 library; a test that needs tracks sets a
    /// [`MusicLibraryModel`](crate::areas::other::MusicLibraryModel).
    pub music_library: crate::areas::other::MusicLibraryModel,
    /// What a successful `25/08` echoes back.
    ///
    /// The default repeats the request, as the documented watch does. A test uses
    /// [`MusicOperationEcho::ResultCodeOnly`](crate::areas::other::MusicOperationEcho::ResultCodeOnly)
    /// or `Different` to exercise the client's echo check.
    pub music_operation_echo: crate::areas::other::MusicOperationEcho,
    /// A deliberate `25/05` reply fault.
    ///
    /// The default answers every page normally. A test arms
    /// [`MusicPageFault::TrailingError`](crate::areas::other::MusicPageFault::TrailingError) to
    /// send an ordinal-free error after page 0, or `MatchingError` to reject page 1 with its
    /// ordinal echoed. See `docs/data/other.md`, "Page correlation".
    pub music_page_fault: crate::areas::other::MusicPageFault,
    /// How this watch answers `27/03` and whether it applies it.
    ///
    /// The default is a successful, applied operation. A test arms
    /// [`WatchfaceOperationModel::CodeZero`](crate::areas::other::WatchfaceOperationModel::CodeZero)
    /// or one of the code/list disagreement variants to prove the client decides by the re-read.
    pub watchface_operation: crate::areas::other::WatchfaceOperationModel,
    /// Makes the first `27/02` after a `27/03` malformed, to exercise the re-read failure.
    pub watchface_reread_fault: bool,
    /// The installed faces `27/02`/`27/06` report and `27/03` mutates.
    ///
    /// The default is [`other::watchfaces`](crate::areas::other::watchfaces); a test can seed a
    /// user face (no factory bit) for a successful delete or another flag mix.
    pub watchfaces: Vec<crate::areas::other::Watchface>,
    /// Accepts the post-auth configure experiment's `01/07`, `01/05` and `01/08`.
    ///
    /// Off by default, like the client switch: a virtual watch that is not part of the experiment
    /// records those commands as policy violations and closes the link.
    /// `docs/fit4-connection-flow.md`, "Post-auth configure experiment".
    pub experiment_configure: bool,
    /// Models the main-device experiment: bits 109/182, the `01/3f`/`01/3e` rows and an optional
    /// upload window that closes unless the declaration arrived (`docs/sim.md`).
    ///
    /// `None` is the observed watch as exported: neither bit and neither policy row.
    pub main_device: Option<MainDeviceModel>,
    /// Models the repeated `37/01` DataSync config request (`docs/sim.md`,
    /// [`DataSyncConfigModel`]); `None` sends none.
    pub datasync_config: Option<DataSyncConfigModel>,
    /// Accepts the Gadgetbridge init-queue experiment's steps.
    ///
    /// Off by default, like the client switch: a virtual watch that is not part of the experiment
    /// records every step as a policy violation and closes the link.
    /// `docs/fit4-connection-flow.md`, "Gadgetbridge init queue experiment".
    pub experiment_gb_init: bool,
    /// Ends a connection after this many served post-authentication commands unless `1a/05`
    /// arrived on it.
    ///
    /// Models the Fit 4's account judgment: every live connection without the account submission
    /// was cut about 26 s after it opened (`docs/data/fit4-observed.md` quirk 8), and the cut
    /// disappeared once `1a/05` was sent (2026-11-23). A synchronous engine has no clock, so the
    /// live 26 s becomes a count of served commands. `None` (the default) keeps the unlimited
    /// connection the exported fixtures describe; tests arm it with
    /// [`SimConfig::with_session_limit`].
    pub session_limit: Option<u32>,
    /// One session command the virtual watch never answers, so a client step times out.
    ///
    /// Models the Fit 4 ignoring a request it does not implement (Gadgetbridge's init chain moves
    /// on after `initTimeout`). `None` answers everything, the default.
    pub ignore_command: Option<(u8, u8)>,
    /// Unsolicited `37/01`/`37/02` pushes injected into every handshake reply batch.
    ///
    /// Models the watch that sends DataSync pushes before the session key exists
    /// (`docs/data/fit4-observed.md` quirk 14). `None` sends none, the default.
    pub auth_pushes: Option<AuthPushes>,
    /// Test seam: the product model `01/07` reports, overriding the model's own identity.
    ///
    /// The Bluetooth name stays the model's (or the scenario's) name, so a test can model a watch
    /// that advertises a Fit 4 name but reports a different product model. `None` uses the model's
    /// documented identity; the client's write identity check then sees the override.
    pub product_model: Option<String>,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            model: SimModel::default(),
            scenario: Scenario::Default,
            seed: DEFAULT_SEED,
            now: DateTime::from_timestamp(DEFAULT_NOW_EPOCH, 0).unwrap_or_default(),
            intent: None,
            pin: DEFAULT_PIN.to_vec(),
            stored_token: DEFAULT_STORED_TOKEN,
            link_parameters: crate::auth::LinkParametersReply::fit4(),
            replay: None,
            upload_pushes: None,
            upload_cutoff: None,
            upload_resume: None,
            music_metadata_timing: MusicMetadataTiming::default(),
            music_stored_name: MusicStoredName::default(),
            music_library: crate::areas::other::MusicLibraryModel::default(),
            music_operation_echo: crate::areas::other::MusicOperationEcho::default(),
            music_page_fault: crate::areas::other::MusicPageFault::default(),
            watchface_operation: crate::areas::other::WatchfaceOperationModel::default(),
            watchface_reread_fault: false,
            watchfaces: crate::areas::other::watchfaces(),
            experiment_configure: false,
            main_device: None,
            datasync_config: None,
            experiment_gb_init: false,
            session_limit: None,
            ignore_command: None,
            auth_pushes: None,
            product_model: None,
        }
    }
}

impl std::fmt::Debug for SimConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SimConfig")
            .field("model", &self.model)
            .field("scenario", &self.scenario)
            .field("seed", &self.seed)
            .field("now", &self.now)
            .field("intent", &self.intent)
            .field("pin", &"<redacted>")
            .field("stored_token", &"<redacted>")
            .field("link_parameters", &self.link_parameters)
            .field("replay", &self.replay)
            .field("upload_pushes", &self.upload_pushes)
            .field("upload_cutoff", &self.upload_cutoff)
            .field("upload_resume", &self.upload_resume)
            .field("music_metadata_timing", &self.music_metadata_timing)
            .field("music_stored_name", &self.music_stored_name)
            .field("music_library", &self.music_library)
            .field("music_operation_echo", &self.music_operation_echo)
            .field("music_page_fault", &self.music_page_fault)
            .field("watchface_operation", &self.watchface_operation)
            .field("watchface_reread_fault", &self.watchface_reread_fault)
            .field("watchfaces", &self.watchfaces.len())
            .field("experiment_configure", &self.experiment_configure)
            .field("main_device", &self.main_device)
            .field("datasync_config", &self.datasync_config)
            .field("experiment_gb_init", &self.experiment_gb_init)
            .field("session_limit", &self.session_limit)
            .field("ignore_command", &self.ignore_command)
            .field("auth_pushes", &self.auth_pushes)
            .field("product_model", &self.product_model)
            .finish()
    }
}

impl SimConfig {
    /// Configuration for one named scenario with every other value at its default.
    #[must_use]
    pub fn for_scenario(scenario: Scenario) -> Self {
        Self {
            scenario,
            ..Self::default()
        }
    }

    /// Selects the watch model and its LinkParams reply.
    ///
    /// The link parameters are replaced with the model's own reply. Set any other
    /// [`SimConfig::link_parameters`] after this call when a test needs to deviate from it.
    #[must_use]
    pub fn with_model(mut self, model: SimModel) -> Self {
        self.model = model;
        self.link_parameters = model.link_parameters();
        self
    }

    /// Overrides the seed.
    #[must_use]
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// Overrides the product model `01/07` reports (see [`SimConfig::product_model`]).
    #[must_use]
    pub fn with_product_model(mut self, product_model: impl Into<String>) -> Self {
        self.product_model = Some(product_model.into());
        self
    }

    /// Overrides the simulated clock.
    #[must_use]
    pub fn with_now(mut self, now: DateTime<Utc>) -> Self {
        self.now = now;
        self
    }

    /// Narrows the policy to one intent.
    #[must_use]
    pub fn with_intent(mut self, intent: Intent) -> Self {
        self.intent = Some(intent);
        self
    }

    /// Accepts the post-auth configure experiment's three commands (see
    /// [`SimConfig::experiment_configure`]).
    #[must_use]
    pub fn with_experiment_configure(mut self, configure: bool) -> Self {
        self.experiment_configure = configure;
        self
    }

    /// Arms the main-device model (see [`SimConfig::main_device`]).
    #[must_use]
    pub fn with_main_device(mut self, main_device: MainDeviceModel) -> Self {
        self.main_device = Some(main_device);
        self
    }

    /// Arms the repeated DataSync config request (see [`SimConfig::datasync_config`] and
    /// [`DataSyncConfigModel`]).
    #[must_use]
    pub fn with_datasync_config(mut self, model: DataSyncConfigModel) -> Self {
        self.datasync_config = Some(model);
        self
    }

    /// Ends a connection after `commands` served post-authentication commands unless `1a/05`
    /// arrived on it (see [`SimConfig::session_limit`]).
    #[must_use]
    pub fn with_session_limit(mut self, commands: u32) -> Self {
        self.session_limit = Some(commands);
        self
    }

    /// Accepts the Gadgetbridge init-queue experiment (see [`SimConfig::experiment_gb_init`]).
    #[must_use]
    pub fn with_experiment_gb_init(mut self, gb_init: bool) -> Self {
        self.experiment_gb_init = gb_init;
        self
    }

    /// Makes the virtual watch ignore one command (see [`SimConfig::ignore_command`]).
    #[must_use]
    pub fn without_answer(mut self, service: u8, command: u8) -> Self {
        self.ignore_command = Some((service, command));
        self
    }

    /// Injects `37/01`/`37/02` pushes into every handshake reply batch (see
    /// [`SimConfig::auth_pushes`]).
    #[must_use]
    pub fn with_auth_pushes(mut self, pushes: AuthPushes) -> Self {
        self.auth_pushes = Some(pushes);
        self
    }

    /// Serves one local run's raw files instead of the generated ones (lane R).
    #[must_use]
    pub fn with_replay(mut self, replay: Arc<ReplayStore>) -> Self {
        self.replay = Some(replay);
        self
    }

    /// Injects one unsolicited `37/01` push at `point` in every music upload.
    #[must_use]
    pub fn with_upload_pushes(mut self, point: UploadPushPoint) -> Self {
        self.upload_pushes = Some(UploadPushes { point, count: 1 });
        self
    }

    /// Injects `count` unsolicited `37/01` pushes per `point`.
    ///
    /// A count at or above the client's skip limit is a flood; the upload must fail safely with an
    /// error instead of reading pushes for ever.
    #[must_use]
    pub fn with_upload_push_flood(mut self, point: UploadPushPoint, count: u32) -> Self {
        self.upload_pushes = Some(UploadPushes { point, count });
        self
    }

    /// Ends the upload connection at `cutoff` and goes silent, like the live Fit 4 did.
    #[must_use]
    pub fn with_upload_cutoff(mut self, cutoff: UploadCutoff) -> Self {
        self.upload_cutoff = Some(cutoff);
        self
    }

    /// Resumes a cut upload the way the live watch might (`Continue`), restarts it, or refuses it.
    ///
    /// Share the [`UploadResume`] between the configs of two connections to model a watch that
    /// remembers the partial file.
    #[must_use]
    pub fn with_upload_resume(mut self, resume: UploadResume) -> Self {
        self.upload_resume = Some(resume);
        self
    }

    /// Sets when the virtual watch asks for the track metadata (`25/09`), see
    /// [`SimConfig::music_metadata_timing`].
    #[must_use]
    pub const fn with_music_metadata_timing(mut self, timing: MusicMetadataTiming) -> Self {
        self.music_metadata_timing = timing;
        self
    }

    /// Sets what the virtual watch calls the file it stored, see [`SimConfig::music_stored_name`].
    #[must_use]
    pub const fn with_music_stored_name(mut self, name: MusicStoredName) -> Self {
        self.music_stored_name = name;
        self
    }

    /// Sets the stored library the virtual watch reports (`25/04`–`25/06`), see
    /// [`SimConfig::music_library`].
    #[must_use]
    pub fn with_music_library(mut self, library: crate::areas::other::MusicLibraryModel) -> Self {
        self.music_library = library;
        self
    }

    /// Sets what a successful `25/08` echoes back, see [`SimConfig::music_operation_echo`].
    #[must_use]
    pub const fn with_music_operation_echo(
        mut self,
        echo: crate::areas::other::MusicOperationEcho,
    ) -> Self {
        self.music_operation_echo = echo;
        self
    }

    /// Arms a `25/05` reply fault, see [`SimConfig::music_page_fault`].
    #[must_use]
    pub const fn with_music_page_fault(
        mut self,
        fault: crate::areas::other::MusicPageFault,
    ) -> Self {
        self.music_page_fault = fault;
        self
    }

    /// Sets the `27/03` reply model (see [`SimConfig::watchface_operation`]).
    #[must_use]
    pub const fn with_watchface_operation(
        mut self,
        model: crate::areas::other::WatchfaceOperationModel,
    ) -> Self {
        self.watchface_operation = model;
        self
    }

    /// Makes the first `27/02` after a `27/03` malformed (see
    /// [`SimConfig::watchface_reread_fault`]).
    #[must_use]
    pub const fn with_watchface_reread_fault(mut self, fault: bool) -> Self {
        self.watchface_reread_fault = fault;
        self
    }

    /// Replaces the installed faces `27/02`/`27/06` report and `27/03` mutates.
    #[must_use]
    pub fn with_watchfaces(mut self, faces: Vec<crate::areas::other::Watchface>) -> Self {
        self.watchfaces = faces;
        self
    }

    /// Name the virtual watch advertises.
    #[must_use]
    pub fn device_name(&self) -> &'static str {
        self.model.device_name_for(self.scenario)
    }
}

/// Bytes the engine produced for one write and whether the link must now close.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SimOutput {
    /// Encoded frames to write back, possibly empty.
    pub bytes: Vec<u8>,
    /// True when the link is closed and no further reply should be expected.
    pub closed: bool,
}

impl SimOutput {
    /// An empty batch that keeps the link open.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// A batch that closes the link after it is written.
    #[must_use]
    pub fn closing(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            closed: true,
        }
    }
}

/// The engine refused to continue.
#[derive(Debug, Error)]
pub enum EngineError {
    /// The incoming bytes were not a valid frame sequence.
    #[error("frame decode failed: {0}")]
    Frame(#[from] ProtoError),
    /// The auth peer rejected a handshake command.
    #[error(transparent)]
    Peer(#[from] SimError),
    /// A transaction envelope could not be sealed or opened.
    #[error("transaction envelope: {0}")]
    Envelope(#[from] EnvelopeError),
    /// A session command arrived before authentication completed.
    #[error("no authenticated session is available")]
    NotAuthenticated,
}

/// A batch of replies and whether the link must close.
#[derive(Debug, Default)]
struct Batch {
    messages: Vec<Message>,
    close: bool,
}

impl Batch {
    fn closing() -> Self {
        Self {
            messages: Vec::new(),
            close: true,
        }
    }
}

/// State of the `drop-mid-file` scenario's first transfer.
#[derive(Debug, Clone, Copy)]
struct DropState {
    file_id: u8,
    size: u32,
    sent: u32,
}

/// One virtual Watch Fit 4 on a byte link.
pub struct SimWatch {
    config: SimConfig,
    dataset: Arc<SimDataset>,
    peer: HiChainClassicPeer,
    cipher: Option<EnvelopeCipher>,
    context: SimContext,
    capabilities: CapabilitiesResponder,
    device: DeviceResponder,
    activity: ActivityResponder,
    sleep: SleepResponder,
    workouts: WorkoutsResponder,
    files: FilesResponder,
    p2p: P2pResponder,
    other: OtherResponder,
    decoder: FrameDecoder,
    slice_size: u16,
    violations: Vec<Violation>,
    served: Vec<(u8, u8)>,
    closed: bool,
    reply_random: SeededRandom,
    drop_state: Option<DropState>,
    declaration: Option<Declaration>,
    phone_info_wait: Option<PhoneInfoWait>,
    phone_info_answer: Option<PhoneInfoAnswer>,
    datasync: Option<DataSyncWait>,
    datasync_answers: Vec<DataSyncAnswer>,
    /// True once this connection received the `1a/05` account submission.
    account_submitted: bool,
    /// Pushes this connection appended to the `1a/05` reply batch.
    account_pushes_sent: u32,
    /// True when a sealed request arrived on a plaintext-transaction model (the MagicWatch 2).
    ///
    /// The real watch would not decrypt it; the engine closes the link and records the fault so a
    /// test can prove the client used the model's own transport.
    sealed_on_plaintext_model: bool,
    /// DataSync pushes sent with the handshake replies, for the tests that arm
    /// [`SimConfig::auth_pushes`].
    auth_pushes_sent: u32,
}

impl std::fmt::Debug for SimWatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SimWatch")
            .field("config", &self.config)
            .field("state", &self.peer.state())
            .field("encrypted", &self.cipher.is_some())
            .field("slice_size", &self.slice_size)
            .field("commands_served", &self.context.commands_served)
            .field("violations", &self.violations)
            .field("closed", &self.closed)
            .finish()
    }
}

impl SimWatch {
    /// Builds the virtual watch for `config`.
    #[must_use]
    pub fn new(config: SimConfig) -> Self {
        // A replay run dates the generated dataset with its own window, so the areas that are not
        // replayed line up with the raw files that are.
        let now = config
            .replay
            .as_ref()
            .map_or(config.now, |replay| replay.until());
        // Each model XORs its own seed offset in, so a Fit family variant has distinct synthetic
        // values while the exported Fit 4 and MagicWatch 2 datasets stay byte-identical.
        let mut dataset =
            SimDataset::generate(config.seed ^ config.model.dataset_seed_offset(), now);
        config.model.apply_to_dataset(&mut dataset);
        config.scenario.apply_to_dataset(&mut dataset);
        if let Some(model) = &config.product_model {
            dataset.device.product_model = model.clone();
        }
        if let Some(model) = config.main_device {
            // The live read on 2026-11-23 showed both bits set on the Fit 4; the exported dataset
            // predates that and stays without them, so only an armed model adds them.
            if model.reverse_capabilities {
                dataset.capabilities.expanded.insert(182);
            }
            if model.multi_device {
                dataset.capabilities.expanded.insert(109);
            }
        }
        let dataset = Arc::new(dataset);
        let peer =
            HiChainClassicPeer::new(peer_config(&config), SeededRandom::from_u64(config.seed));
        let responders = responders(Arc::clone(&dataset), &config);
        let slice_size = config.link_parameters.slice_size;
        let reply_random = SeededRandom::from_u64(config.seed ^ 0xa5a5_a5a5_a5a5_a5a5);
        let context = SimContext {
            now,
            encrypted: false,
            rng: ChaCha20Rng::seed_from_u64(config.seed),
            commands_served: 0,
            scenario: config.scenario,
            model: config.model,
        };
        let (capabilities, device, activity, sleep, workouts, files, p2p, other) = responders;
        let datasync = config.datasync_config.map(|_| DataSyncWait {
            sent: 0,
            since: None,
        });
        Self {
            config,
            dataset,
            peer,
            cipher: None,
            context,
            capabilities,
            device,
            activity,
            sleep,
            workouts,
            files,
            p2p,
            other,
            decoder: FrameDecoder::new(),
            slice_size,
            violations: Vec::new(),
            served: Vec::new(),
            closed: false,
            reply_random,
            drop_state: None,
            declaration: None,
            phone_info_wait: None,
            phone_info_answer: None,
            datasync,
            datasync_answers: Vec::new(),
            account_submitted: false,
            account_pushes_sent: 0,
            sealed_on_plaintext_model: false,
            auth_pushes_sent: 0,
        }
    }

    /// Builds a watch whose transaction envelope is already open, for the conformance export.
    ///
    /// The export records post-authentication area traffic; the handshake itself is covered by the
    /// S1 fixture replays and by [`SimWatch::new`]'s engine tests, so no auth transcript is faked
    /// here. `key` must be the same key the exporting client uses.
    pub(crate) fn with_session(config: SimConfig, key: &[u8]) -> Result<Self, EngineError> {
        let mut watch = Self::new(config);
        if watch.config.model.transactions_encrypted() {
            let method = watch.config.link_parameters.encryption_method.unwrap_or(0);
            watch.cipher = Some(EnvelopeCipher::new(
                key.to_vec(),
                method,
                watch.config.link_parameters.support_type,
                0,
            )?);
        }
        Ok(watch)
    }

    /// The generated dataset, including the scenario's deviations.
    #[must_use]
    pub fn dataset(&self) -> &SimDataset {
        &self.dataset
    }

    /// Scenario being played.
    #[must_use]
    pub fn scenario(&self) -> Scenario {
        self.config.scenario
    }

    /// Watch model being played.
    #[must_use]
    pub fn model(&self) -> SimModel {
        self.config.model
    }

    /// True when a sealed request arrived on a plaintext-transaction model.
    ///
    /// Only the MagicWatch 2 can set this. A client that follows the profile sends plaintext
    /// requests; a sealed one would mean it ignored `transactions_encrypted = false`.
    #[must_use]
    pub fn sealed_on_plaintext_model(&self) -> bool {
        self.sealed_on_plaintext_model
    }

    /// The configured intent, or `None` when the policy accepts every documented intent.
    #[must_use]
    pub fn intent(&self) -> Option<Intent> {
        self.config.intent
    }

    /// Name the virtual watch advertises.
    #[must_use]
    pub fn device_name(&self) -> &'static str {
        self.config.device_name()
    }

    /// Current handshake state.
    #[must_use]
    pub fn state(&self) -> PeerState {
        self.peer.state()
    }

    /// Session key once the handshake finished.
    #[must_use]
    pub fn session_key(&self) -> Option<SessionKey> {
        self.peer.session_key()
    }

    /// Length of the session key once it is available; the value itself stays private.
    #[must_use]
    pub fn session_key_len(&self) -> Option<usize> {
        self.peer.session_key().map(|key| key.as_bytes().len())
    }

    /// True when the transaction envelope is open.
    ///
    /// A plaintext-transaction model (the MagicWatch 2) never opens it, so this stays false even
    /// after authentication.
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.cipher.is_some()
    }

    /// The `01/3e` declaration this connection received, when the host sent one.
    #[must_use]
    pub fn main_device_declaration(&self) -> Option<&Declaration> {
        self.declaration.as_ref()
    }

    /// The `01/10` answer this connection received, when the host sent one.
    #[must_use]
    pub fn phone_info_answer(&self) -> Option<&PhoneInfoAnswer> {
        self.phone_info_answer.as_ref()
    }

    /// The `37/01` answers this connection sent, in arrival order.
    #[must_use]
    pub fn datasync_answers(&self) -> &[DataSyncAnswer] {
        &self.datasync_answers
    }

    /// Commands served on this connection.
    #[must_use]
    pub fn commands_served(&self) -> u32 {
        self.context.commands_served
    }

    /// True when this connection received the `1a/05` account submission.
    #[must_use]
    pub fn account_submitted(&self) -> bool {
        self.account_submitted
    }

    /// Pushes this connection appended to the `1a/05` reply batch.
    ///
    /// The Fit 4 sends two (`37/04` DataSync and `0f/04` Weather); the MagicWatch 2 sends none.
    #[must_use]
    pub fn account_pushes_sent(&self) -> u32 {
        self.account_pushes_sent
    }

    /// DataSync pushes this connection sent with its handshake replies.
    ///
    /// Zero unless the test armed [`SimConfig::auth_pushes`].
    #[must_use]
    pub fn auth_pushes_sent(&self) -> u32 {
        self.auth_pushes_sent
    }

    /// Post-authentication commands the engine answered, in arrival order.
    ///
    /// Handshake commands are not listed. This is what a test needs to prove an ordering, for
    /// example that the experiment's `01/07`, `01/05` and `01/08` arrive before capability
    /// discovery.
    #[must_use]
    pub fn served_commands(&self) -> &[(u8, u8)] {
        &self.served
    }

    /// File transfers the client acknowledged with `2C/06` or `0A/06`, in order.
    #[must_use]
    pub fn completed_files(&self) -> &[areas::files::CompletedFile] {
        self.files.completed()
    }

    /// The last music file uploaded over `28`/`25/09`, when the client finished one.
    #[must_use]
    pub fn uploaded_music(&self) -> Option<&areas::other::UploadedMusic> {
        self.other.uploaded_music()
    }

    /// The music library this connection holds after any `25/08` deletes.
    ///
    /// Each connection starts from the configured [`SimConfig::music_library`], so this is the
    /// state the watch just changed, not a later connection's copy.
    #[must_use]
    pub fn music_library(&self) -> &areas::other::MusicLibraryModel {
        self.other.music_library()
    }

    /// The installed watchfaces this connection holds after any `27/03` operations.
    #[must_use]
    pub fn watchfaces(&self) -> &[areas::other::Watchface] {
        self.other.watchfaces()
    }

    /// The slice size replies are framed at.
    #[must_use]
    pub fn slice_size(&self) -> u16 {
        self.slice_size
    }

    /// Commands refused by the policy, in arrival order.
    #[must_use]
    pub fn violations(&self) -> &[Violation] {
        &self.violations
    }

    /// True once the engine closed the link.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// PIN the watch displays in the binding scenarios.
    #[must_use]
    pub fn pin(&self) -> &[u8] {
        &self.config.pin
    }

    /// Verified `authToken` the bound scenarios accept.
    #[must_use]
    pub fn stored_token(&self) -> &[u8; 32] {
        &self.config.stored_token
    }

    /// Closes the link; further calls return a closed batch.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Feeds received bytes to the watch and returns the frames to write back.
    ///
    /// # Errors
    ///
    /// [`EngineError::Frame`] for malformed bytes, [`EngineError::Peer`] when the auth peer
    /// refuses a handshake command, [`EngineError::Envelope`] when a request envelope does not
    /// open, and [`EngineError::NotAuthenticated`] when a session command arrives before the
    /// handshake completed. The link is closed in every error case.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<SimOutput, EngineError> {
        if self.closed {
            return Ok(SimOutput {
                bytes: Vec::new(),
                closed: true,
            });
        }
        if self.config.scenario == Scenario::PhoneBusy {
            // The watch is connected to the phone: it never answers link parameters and drops the
            // link (`docs/fit4-connection-flow.md`, "phone-busy" in the simulator plan).
            self.closed = true;
            return Ok(SimOutput {
                bytes: Vec::new(),
                closed: true,
            });
        }

        let messages = match self.decoder.push(bytes) {
            Ok(messages) => messages,
            Err(error) => {
                self.closed = true;
                return Err(EngineError::Frame(error));
            }
        };

        let mut output = Vec::new();
        for request in messages {
            let batch = match self.dispatch(&request) {
                Ok(batch) => batch,
                Err(error) => {
                    self.closed = true;
                    return Err(error);
                }
            };
            for reply in &batch.messages {
                match encode_frames(reply, self.slice_size) {
                    Ok(frames) => output.extend(frames.concat()),
                    Err(error) => {
                        self.closed = true;
                        return Err(EngineError::Frame(error));
                    }
                }
            }
            if batch.close {
                self.closed = true;
                return Ok(SimOutput::closing(output));
            }
        }
        Ok(SimOutput {
            bytes: output,
            closed: false,
        })
    }

    /// One decoded request to one batch of replies.
    fn dispatch(&mut self, request: &Message) -> Result<Batch, EngineError> {
        if !self.permitted(request.service, request.command) {
            self.violations
                .push(Violation::new(request.service, request.command));
            return Ok(Batch::closing());
        }
        if is_auth_command(request) {
            return self.dispatch_auth(request);
        }
        self.dispatch_session(request)
    }

    /// Policy check for one host-to-watch command.
    fn permitted(&self, service: u8, command: u8) -> bool {
        let direction = Direction::HostToWatch;
        let mut experiment = policy::Experiment::OFF;
        if self.config.experiment_configure {
            experiment = experiment.with(policy::Experiment::CONFIGURE);
        }
        if self.config.main_device.is_some() {
            experiment = experiment.with(policy::Experiment::MAIN_DEVICE);
        }
        if self.config.datasync_config.is_some() {
            experiment = experiment.with(policy::Experiment::DATASYNC_REPLY);
        }
        if self.config.experiment_gb_init {
            experiment = experiment.with(policy::Experiment::GB_INIT);
        }
        match self.config.intent {
            Some(intent) => {
                policy::is_allowed_with(intent, service, command, direction, experiment)
            }
            None => {
                policy::is_allowed_with(Intent::Probe, service, command, direction, experiment)
                    || policy::is_allowed_with(
                        Intent::Pair,
                        service,
                        command,
                        direction,
                        experiment,
                    )
                    || policy::is_allowed_with(
                        Intent::UploadMusic,
                        service,
                        command,
                        direction,
                        experiment,
                    )
                    || policy::is_allowed_with(
                        Intent::MusicManage,
                        service,
                        command,
                        direction,
                        experiment,
                    )
                    || policy::is_allowed_with(
                        Intent::WatchfaceManage,
                        service,
                        command,
                        direction,
                        experiment,
                    )
                    || Area::ALL.into_iter().any(|area| {
                        policy::is_allowed_with(
                            Intent::Fetch(area),
                            service,
                            command,
                            direction,
                            experiment,
                        )
                    })
            }
        }
    }

    /// The HiChain classic handshake.
    fn dispatch_auth(&mut self, request: &Message) -> Result<Batch, EngineError> {
        let mut replies = self.peer.handle(request)?;
        // The link reply fixes the slice size every later reply is framed at.
        if request.command == crate::auth::LINK_PARAMETERS {
            self.slice_size = self.config.link_parameters.slice_size;
        }
        // The pushes travel with the step reply, before the session key exists on the host side.
        replies.extend(self.auth_push_batch());
        self.open_envelope()?;
        Ok(Batch {
            messages: replies,
            close: false,
        })
    }

    /// The DataSync pushes this virtual watch interleaves with its handshake replies.
    fn auth_push_batch(&mut self) -> Vec<Message> {
        let Some(pushes) = self.config.auth_pushes else {
            return Vec::new();
        };
        let mut messages = Vec::new();
        for (command, count) in [
            (DATASYNC_CONFIG_COMMAND, pushes.config),
            (DATASYNC_EVENT_COMMAND, pushes.event),
        ] {
            for copy in 0..count {
                let seed = 0x5eed_f17a_u64
                    .wrapping_add(u64::from(self.auth_pushes_sent))
                    .wrapping_add(u64::from(copy));
                messages.push(Message::new(
                    DATASYNC_SERVICE,
                    command,
                    auth_push_payload(command, seed),
                ));
                self.auth_pushes_sent = self.auth_pushes_sent.saturating_add(1);
            }
        }
        messages
    }

    /// Opens the transaction envelope once the peer has a session credential.
    fn open_envelope(&mut self) -> Result<(), EngineError> {
        if self.cipher.is_some() || !self.config.model.transactions_encrypted() {
            // A plaintext-transaction model keeps the session key but skips the envelope: its
            // Gadgetbridge coordinator returns `isTransactionCrypted() = false`.
            return Ok(());
        }
        let Some(key) = SessionCredential::session_credential(&self.peer) else {
            return Ok(());
        };
        let method = self.config.link_parameters.encryption_method.unwrap_or(0);
        self.cipher = Some(EnvelopeCipher::new(
            key.to_vec(),
            method,
            self.config.link_parameters.support_type,
            0,
        )?);
        Ok(())
    }

    /// One post-authentication request: decrypt, dispatch and seal the replies.
    fn dispatch_session(&mut self, request: &Message) -> Result<Batch, EngineError> {
        let encrypted = is_encrypted_envelope(&request.payload);
        if encrypted && !self.config.model.transactions_encrypted() {
            // The MagicWatch 2 reads plaintext requests; a sealed one is a client that ignored
            // the profile. Flag it and close instead of inventing a watch-side decryption.
            self.sealed_on_plaintext_model = true;
            return Ok(Batch::closing());
        }
        let payload = if encrypted {
            let cipher = self.cipher.as_ref().ok_or(EngineError::NotAuthenticated)?;
            cipher.open(&request.payload)?
        } else {
            request.payload.clone()
        };
        let message = Message::new(request.service, request.command, payload);
        self.context.encrypted = encrypted;

        if let Some(wait) = self.phone_info_wait {
            if message.service == 0x01 && message.command == PHONE_INFO_COMMAND {
                // The host answered: the watch is satisfied and does not reply
                // (`GetPhoneInfoRequest` sets `addToResponse = false`).
                self.phone_info_wait = None;
                self.phone_info_answer = Some(PhoneInfoAnswer {
                    payload: message.payload.clone(),
                });
            } else {
                let seen = wait.seen.saturating_add(1);
                if seen > wait.grace {
                    self.phone_info_wait = None;
                    self.closed = true;
                    return Ok(Batch::closing());
                }
                self.phone_info_wait = Some(PhoneInfoWait { seen, ..wait });
            }
        }
        if let Some((relationship, name)) = main_device_declaration(&message) {
            // Only a later chunk of this same connection may observe it; each `SimWatch` is one
            // connection, so no reset is needed.
            if relationship == 1 {
                self.other.declare_main_device();
            }
            self.declaration = Some(Declaration { relationship, name });
        }
        let mut replies = if self.session_limit_cut(&message) {
            self.session_limit_replies(&message)
        } else if self.config.ignore_command == Some((message.service, message.command)) {
            Vec::new()
        } else {
            self.answer(&message)
        };
        self.note_datasync_answer(&message);
        self.request_phone_info(&message, &mut replies);
        let close = self.apply_drop_mid_file(&message, &mut replies)
            | self.request_datasync_config(&mut replies);
        self.inject_upload_pushes(&message, &mut replies);
        self.context.commands_served = self.context.commands_served.saturating_add(1);
        self.served.push((message.service, message.command));

        // The Fit 4's upload cut-off burst goes out clear even on an encrypted session (live trace
        // 2026-11-22: plaintext `28/06` frames with a `7f` tag). Only an armed upload fault
        // produces watch-to-host `28/06` messages, so no other reply can take this path.
        let plaintext_burst = self.upload_fault_armed()
            && replies.iter().any(|reply| {
                reply.service == UPLOAD_SERVICE && reply.command == UPLOAD_CHUNK_COMMAND
            });
        if encrypted && !plaintext_burst {
            let cipher = self.cipher.as_mut().ok_or(EngineError::NotAuthenticated)?;
            let mut sealed = Vec::with_capacity(replies.len());
            for reply in replies {
                let payload = cipher.seal(&reply.payload, &self.reply_random)?;
                sealed.push(Message::new(reply.service, reply.command, payload));
            }
            replies = sealed;
        }

        Ok(Batch {
            messages: replies,
            close,
        })
    }

    /// Routes one decrypted session request to the account reply or an area responder.
    fn answer(&mut self, request: &Message) -> Vec<Message> {
        if request.service == 0x01 && request.command == PHONE_INFO_COMMAND {
            // The host's `01/10` answer: Gadgetbridge's `GetPhoneInfoRequest` has
            // `addToResponse = false`, and the watch does not answer it either.
            return Vec::new();
        }
        if request.service == DATASYNC_SERVICE && request.command == DATASYNC_CONFIG_COMMAND {
            // The host's `37/01` answer to the watch's own config request; the watch records it and
            // says nothing back (`SendDataSyncConfigCommand` sets `addToResponse = false`).
            return Vec::new();
        }
        if request.service == ACCOUNT_SERVICE && request.command == ACCOUNT_COMMAND {
            // The reply itself was never captured (`docs/fit4-connection-flow.md`, open points),
            // so the virtual watch answers with an empty TLV body and the two pushes the Fit 4
            // sends in the same batch. Documented as a gap in `docs/sim.md`.
            let mut replies = vec![Message::new(ACCOUNT_SERVICE, ACCOUNT_COMMAND, Vec::new())];
            if self.config.model.account_pushes() {
                let pushes = other::account_pushes();
                self.account_pushes_sent = self
                    .account_pushes_sent
                    .saturating_add(u32::try_from(pushes.len()).unwrap_or(0));
                replies.extend(pushes);
            }
            return replies;
        }
        if let Some(replies) = self.capabilities.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.device.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.activity.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.sleep.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.workouts.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.files.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.p2p.handle(request, &mut self.context) {
            return replies;
        }
        if let Some(replies) = self.other.handle(request, &mut self.context) {
            return replies;
        }
        // Policy allows the command but the virtual watch does not implement it (contacts on the
        // observed Fit 4, for example). Answer with the no-data result instead of hanging the
        // client; `areas::other` leaves unadvertised services to the engine for exactly this.
        vec![areas::error_reply(request, areas::RESULT_NO_DATA)]
    }

    /// Records the `1a/05` submission and reports whether the modelled session window is spent.
    ///
    /// The window is the Fit 4's account judgment: without the submission every live connection
    /// was cut about 26 s after it opened, and the cut disappeared once `1a/05` was sent
    /// (`docs/data/fit4-observed.md` quirk 8). The synchronous engine counts served commands
    /// instead of seconds. Once the count is reached and no `1a/05` arrived, the connection ends
    /// like the live cut: an upload gets the plaintext `28/06` burst and goes silent, every other
    /// command a `7f = 100004` refusal that a resumable reader reconnects from.
    fn session_limit_cut(&mut self, message: &Message) -> bool {
        if message.service == ACCOUNT_SERVICE && message.command == ACCOUNT_COMMAND {
            self.account_submitted = true;
            return false;
        }
        self.config
            .session_limit
            .is_some_and(|limit| !self.account_submitted && self.context.commands_served >= limit)
    }

    /// The reply the modelled session window sends once it is spent.
    fn session_limit_replies(&mut self, message: &Message) -> Vec<Message> {
        if message.service == UPLOAD_SERVICE {
            self.other.session_cut()
        } else {
            vec![areas::error_reply(message, areas::RESULT_SESSION_TOO_LONG)]
        }
    }

    /// Emits the phone-info request and its two pushes after a `01/3e` main-device declaration.
    ///
    /// Live 2026-11-23: within 60 ms of `01/3e` the watch sent `37/01`, an encrypted `01/10`
    /// phone-info request, `37/01` again and `37/02`, and never a direct `01/3e` reply. The model
    /// sends one `37/01`, the request and `37/02` in the same batch as the declaration's reply.
    fn request_phone_info(&mut self, request: &Message, replies: &mut Vec<Message>) {
        let Some(model) = self.config.main_device else {
            return;
        };
        let Some(fault) = model.phone_info else {
            return;
        };
        if main_device_declaration(request)
            .is_none_or(|(relationship, _)| relationship != MAIN_DEVICE_RELATIONSHIP)
        {
            return;
        }
        replies.push(Message::new(
            UPLOAD_PUSH_SERVICE,
            UPLOAD_PUSH_COMMAND,
            UPLOAD_PUSH_PAYLOAD.to_vec(),
        ));
        let payload = match fault {
            PhoneInfoFault::Request(tags) => Tlv::encode(
                &tags
                    .iter()
                    .map(|tag| TlvField::new(*tag, Vec::new()))
                    .collect::<Vec<_>>(),
            ),
            PhoneInfoFault::Acknowledge => Tlv::encode(&[TlvField::new(
                0x7f,
                crate::areas::RESULT_OK.to_be_bytes().to_vec(),
            )]),
        };
        replies.push(Message::new(0x01, PHONE_INFO_COMMAND, payload));
        replies.push(Message::new(
            UPLOAD_PUSH_SERVICE,
            DATASYNC_EVENT_COMMAND,
            UPLOAD_PUSH_PAYLOAD.to_vec(),
        ));
        if matches!(fault, PhoneInfoFault::Request(_)) {
            self.phone_info_wait = Some(PhoneInfoWait {
                grace: model.phone_info_grace,
                seen: 0,
            });
        }
    }

    /// Records a host answer to the watch's `37/01` config request.
    ///
    /// The live watch stops repeating the request as soon as the host answers, so the model ends
    /// its copies and disarms the upload window (`docs/data/fit4-observed.md` quirk 13).
    fn note_datasync_answer(&mut self, request: &Message) {
        if request.service != DATASYNC_SERVICE || request.command != DATASYNC_CONFIG_COMMAND {
            return;
        }
        self.datasync_answers.push(DataSyncAnswer {
            payload: request.payload.clone(),
        });
        self.datasync = None;
        self.other.answer_datasync_config();
    }

    /// Sends the configured `37/01` copies and closes the connection when they stay unanswered.
    ///
    /// The engine is synchronous, so "about five seconds apart" and "about 11.5 s after the third
    /// copy" become served-command counts ([`DataSyncConfigModel::points`] and
    /// [`DataSyncConfigModel::grace`]). Returns `true` when the connection must end.
    fn request_datasync_config(&mut self, replies: &mut Vec<Message>) -> bool {
        let Some(model) = self.config.datasync_config else {
            return false;
        };
        let Some(mut wait) = self.datasync else {
            return false;
        };
        let served = self.context.commands_served;
        if wait.sent < 3 {
            let index = usize::try_from(wait.sent).unwrap_or(0).min(2);
            if served >= model.points[index] {
                replies.push(Message::new(
                    DATASYNC_SERVICE,
                    DATASYNC_CONFIG_COMMAND,
                    datasync_config_request_payload(),
                ));
                wait.sent = wait.sent.saturating_add(1);
                if wait.sent == 3 {
                    wait.since = Some(served);
                }
                self.datasync = Some(wait);
            }
            return false;
        }
        wait.since
            .is_some_and(|since| served >= since.saturating_add(model.grace))
    }

    /// Applies the `drop-mid-file` fault and reports whether the link must close.
    fn apply_drop_mid_file(&mut self, request: &Message, replies: &mut Vec<Message>) -> bool {
        if self.config.scenario != Scenario::DropMidFile {
            return false;
        }
        if request.service == 0x2c
            && request.command == 0x01
            && self.drop_state.is_none()
            && let Some(reply) = replies.first()
            && let Ok(tlv) = Tlv::parse(&reply.payload)
            && let (Some(file_id), Some(size)) = (
                tlv.first(0x03).and_then(areas::be_int),
                tlv.first(0x04).and_then(areas::be_int),
            )
            && let Ok(file_id) = u8::try_from(file_id)
        {
            self.drop_state = Some(DropState {
                file_id,
                size,
                sent: 0,
            });
            return false;
        }

        let Some(mut state) = self.drop_state else {
            return false;
        };
        if request.service != 0x2c || request.command != 0x04 {
            return false;
        }
        let requested_file = Tlv::parse(&request.payload)
            .ok()
            .and_then(|tlv| tlv.first(0x01).and_then(areas::be_int))
            .and_then(|value| u8::try_from(value).ok());
        if requested_file != Some(state.file_id) {
            return false;
        }

        let half = state.size / DROP_FRACTION_DENOMINATOR;
        let mut keep = 0_usize;
        for reply in replies.iter() {
            keep += 1;
            if reply.service == 0x2c && reply.command == 0x05 {
                let data = reply
                    .payload
                    .len()
                    .saturating_sub(areas::files::PUSH_HEADER_LEN);
                state.sent = state
                    .sent
                    .saturating_add(u32::try_from(data).unwrap_or(u32::MAX));
            }
            if state.sent >= half {
                break;
            }
        }
        replies.truncate(keep);
        self.drop_state = Some(state);
        state.sent >= half
    }

    /// True when an upload fault may produce the plaintext cut-off burst.
    fn upload_fault_armed(&self) -> bool {
        self.config.upload_cutoff.is_some()
            || self.config.session_limit.is_some()
            || self
                .config
                .main_device
                .is_some_and(|model| model.upload_window.is_some())
    }

    /// Adds the configured unsolicited `37/01` pushes to the batch answering `request`.    ///
    /// The pushes are ordinary watch-to-host messages, so they travel sealed in the same batch as
    /// the reply they follow (or precede) and the client must skip them without a reply. Nothing is
    /// injected unless [`SimConfig::upload_pushes`] is set.
    fn inject_upload_pushes(&self, request: &Message, replies: &mut Vec<Message>) {
        let Some(fault) = self.config.upload_pushes else {
            return;
        };
        if request.service != UPLOAD_SERVICE {
            return;
        }
        let pushes: Vec<Message> = (0..fault.count)
            .map(|_| {
                Message::new(
                    UPLOAD_PUSH_SERVICE,
                    UPLOAD_PUSH_COMMAND,
                    UPLOAD_PUSH_PAYLOAD.to_vec(),
                )
            })
            .collect();
        match fault.point {
            // Same batch, ahead of the acknowledgement: the host is waiting for `28/02` when it
            // reads these.
            UploadPushPoint::BeforeFileInfoAck if request.command == FILE_INFO => {
                insert_pushes(replies, 0, pushes);
            }
            // Same batch, after the acknowledgement and before the `28/03` file-id request.
            UploadPushPoint::AfterFileInfo if request.command == FILE_INFO => {
                let index = replies.len();
                insert_pushes(replies, index, pushes);
            }
            // Between two chunks: only when the host's chunk is answered by the next `28/05`.
            UploadPushPoint::BetweenChunks
                if request.command == UPLOAD_CHUNK_COMMAND
                    && replies.iter().any(|reply| reply.command == NEXT_CHUNK) =>
            {
                insert_pushes(replies, 0, pushes);
            }
            // Immediately ahead of the `25/09` metadata request, whether the watch asks for it
            // before the consult or after the `28/07` completion.
            UploadPushPoint::BeforeMetadata => {
                if let Some(index) = replies.iter().position(|reply| {
                    reply.service == MUSIC_SERVICE && reply.command == MUSIC_FILE_INFO
                }) {
                    insert_pushes(replies, index, pushes);
                }
            }
            _ => {}
        }
    }
}

/// Inserts `pushes` into `replies` at `index`, keeping the order of the existing messages.
fn insert_pushes(replies: &mut Vec<Message>, index: usize, pushes: Vec<Message>) {
    let tail = replies.split_off(index);
    replies.extend(pushes);
    replies.extend(tail);
}

/// Parses Gadgetbridge's `01/3e` set-up-device-status body when `request` is one.
///
/// The layout is `01` = relationship byte, `02` = the watch's name, `03` = `00`
/// (`DeviceConfig.SetUpDeviceStatusRequest`); only relationship `1` means "main device".
fn main_device_declaration(request: &Message) -> Option<(u8, String)> {
    if request.service != 0x01 || request.command != 0x3e {
        return None;
    }
    let tlv = Tlv::parse(&request.payload).ok()?;
    let relationship = *tlv.first(0x01)?.first()?;
    let name = String::from_utf8(tlv.first(0x02)?.to_vec()).ok()?;
    Some((relationship, name))
}

/// True when `request` belongs to the classic HiChain handshake.
fn is_auth_command(request: &Message) -> bool {
    request.service == crate::auth::SERVICE && AUTH_COMMANDS.contains(&request.command)
}

/// Auth peer configuration for one scenario.
fn peer_config(config: &SimConfig) -> HiChainClassicConfig {
    let pinned = || Some(Pin::new(config.pin.clone()));
    let base = HiChainClassicConfig {
        link_parameters: config.link_parameters,
        pin: None,
        ..HiChainClassicConfig::default()
    };
    match config.scenario {
        Scenario::FirstBind => HiChainClassicConfig {
            pin: pinned(),
            ..base
        },
        Scenario::BadProof => HiChainClassicConfig {
            pin: pinned(),
            corrupt_first_peer_proof: true,
            ..base
        },
        Scenario::ResumeBind => HiChainClassicConfig {
            stored_auth_token: Some(config.stored_token),
            stored_token_is_verified: false,
            ..base
        },
        Scenario::ForgottenStep1 => HiChainClassicConfig {
            pin: pinned(),
            stored_auth_token: Some(config.stored_token),
            stored_token_is_verified: true,
            refuse_op2_message: Some(17),
            ..base
        },
        Scenario::Default
        | Scenario::PhoneBusy
        | Scenario::DropMidFile
        | Scenario::SlowLink
        | Scenario::UnknownModel => HiChainClassicConfig {
            stored_auth_token: Some(config.stored_token),
            stored_token_is_verified: true,
            ..base
        },
    }
}

/// Area responders in dispatch order.
fn responders(
    dataset: Arc<SimDataset>,
    config: &SimConfig,
) -> (
    CapabilitiesResponder,
    DeviceResponder,
    ActivityResponder,
    SleepResponder,
    WorkoutsResponder,
    FilesResponder,
    P2pResponder,
    OtherResponder,
) {
    let ecg = dataset.capabilities.expanded.contains(&106);
    let mut files =
        FilesResponder::new(Arc::clone(&dataset), config.link_parameters.slice_size).with_ecg(ecg);
    if let Some(replay) = config.replay.clone() {
        files = files.with_replay(replay);
    }
    (
        CapabilitiesResponder::new(Arc::clone(&dataset)),
        DeviceResponder::new(Arc::clone(&dataset)),
        ActivityResponder::new(Arc::clone(&dataset)),
        SleepResponder::new(Arc::clone(&dataset)),
        WorkoutsResponder::new(Arc::clone(&dataset)),
        files,
        P2pResponder::new(),
        OtherResponder::new(dataset)
            .with_upload(config.upload_cutoff, config.upload_resume.clone())
            .with_music_metadata(config.music_metadata_timing, config.music_stored_name)
            .with_music_library(config.music_library.clone())
            .with_music_operation_echo(config.music_operation_echo)
            .with_music_page_fault(config.music_page_fault)
            .with_watchfaces(config.watchfaces.clone())
            .with_watchface_operation(config.watchface_operation)
            .with_watchface_reread_fault(config.watchface_reread_fault)
            .with_main_device(config.main_device)
            .with_datasync_config(config.datasync_config),
    )
}

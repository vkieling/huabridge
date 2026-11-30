//! Request/response engine wiring auth peers and area responders.
//!
//! One [`SimWatch`] is one virtual watch on one byte link. It decodes frames at the
//! negotiated slice size, runs the HiChain classic peer for the handshake commands, then opens the
//! transaction envelope with the peer's session key and dispatches each decrypted request to the
//! area responders. Replies are sealed when the request was sealed, and the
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
use crate::auth::hichain_lite::{HiChainLiteConfig, HiChainLitePeer};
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
/// Host bytes the `drop-mid-handshake` scenario delivers before closing the link.
///
/// The `01/01`, `01/16`, `01/33` and `01/2c` requests together are a few hundred bytes; 700 lands
/// inside the HiChain op-1 exchange, so the pending credential exists but the bind cannot finish.
pub const DROP_MID_HANDSHAKE_BYTES: usize = 700;
/// Bytes of the first reply batch the `truncated-reply` scenario writes before going silent.
///
/// Eight bytes cover the frame header and CRC but never a whole TLV message, so the host's
/// decoder waits for the rest and reaches its own deadline.
pub const TRUNCATED_REPLY_BYTES: usize = 8;
/// Commands the `session-cut` scenario serves before the Fit 4 account cut.
///
/// The live cut is time-based (about 26 s); a synchronous engine counts served commands instead,
/// exactly like [`SimConfig::with_session_limit`]. Twelve leaves room for capability discovery,
/// the account step and the first area commands.
pub const SESSION_CUT_COMMANDS: u32 = 12;
/// Service/command of the synthetic push used by [`PushFault`]: the DataSync event `37/02`.
const PUSH_FAULT_PUSH: (u8, u8) = (DATASYNC_SERVICE, DATASYNC_EVENT_COMMAND);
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
/// `01/10` PhoneInfo: a watch-initiated request the host may answer.
const PHONE_INFO_COMMAND: u8 = 0x10;
/// `37/02` DataSync event push.
const DATASYNC_EVENT_COMMAND: u8 = 0x02;
/// Service of the DataSync family (`DataSync.id`).
pub const DATASYNC_SERVICE: u8 = 0x37;
/// Command of `DataSync.ConfigCommand`, the config request the Fit 4 repeats.
pub const DATASYNC_CONFIG_COMMAND: u8 = 0x01;
/// Service of the unsolicited push the virtual watch injects during a music upload: DataSync.
pub const UPLOAD_PUSH_SERVICE: u8 = DATASYNC_SERVICE;
/// Command of that push: `DataSync.ConfigCommand`, watch-initiated.
pub const UPLOAD_PUSH_COMMAND: u8 = DATASYNC_CONFIG_COMMAND;
/// Dummy body of the injected push.
///
/// The Fit 4's `37/01` body was never captured and `docs/data/fit4-observed.md` records no payload
/// details, so the client must ignore the bytes. One empty TLV field keeps it well formed.
pub const UPLOAD_PUSH_PAYLOAD: [u8; 2] = [0x01, 0x00];

/// Dummy body of an arbitrary injected push.
///
/// Like [`UPLOAD_PUSH_PAYLOAD`], one empty TLV field keeps the synthetic message well formed. The
/// host must skip it without parsing; the live body was never captured.
pub const INJECTED_PUSH_PAYLOAD: [u8; 2] = [0x01, 0x00];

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

/// Size of one `28/06` sub-packet and of one `28/05` request, as the virtual watch asks them.
///
/// The default is the synthetic watch's own 4,096-byte unit and request. [`UploadRound::FIT_4`] is
/// the live Fit 4's pair: 935-byte sub-packets, eight per round (`7480 = 8 × 935`). It exists so
/// the batching path can be exercised with the round shape the live measurement will use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadRound {
    /// `28/04` tag `05`, the largest bytes in one `28/06` sub-packet.
    pub unit_size: u32,
    /// `28/05` tag `03`, the largest bytes one request asks for (`8 × 935` on the Fit 4).
    pub chunk_size: u32,
}

impl UploadRound {
    /// The live Fit 4's observed round.
    pub const FIT_4: Self = Self {
        unit_size: 935,
        chunk_size: 7_480,
    };
}

impl Default for UploadRound {
    fn default() -> Self {
        Self {
            unit_size: crate::areas::other::UPLOAD_UNIT_SIZE,
            chunk_size: crate::areas::other::UPLOAD_CHUNK_SIZE,
        }
    }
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
/// metadata"). A `25/09` can be answered at any point while the connection stays open and the
/// announced track outlives the file-upload state, so both orders are possible; the model starts
/// with the observed one.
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
/// The original display name is sent in `28/02` and a strict client matches the request's name
/// against exactly that. The Fit 4 renamed the uploaded file to a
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

/// One arbitrary unsolicited watch push injected into a request's reply batch.
///
/// The live Fit 4 pushes messages the host never asked for: `34/01` arrived during the music
/// capability read (2026-11-29), and DataSync events (`37/02`) arrive on ordinary connections.
/// Each entry names the request whose batch carries the push and the pushed service/command, so a
/// test can reproduce one exact live interleaving without a new fault variant. The default is no
/// injected push, so every scenario and the fixture export stay byte-identical.
///
/// The push body is a synthetic, empty TLV field: the host must skip it without parsing, and the
/// real bodies were never captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InjectedPush {
    /// Service of the host request whose reply batch carries the push.
    pub request_service: u8,
    /// Command of that request.
    pub request_command: u8,
    /// Service of the pushed watch message.
    pub service: u8,
    /// Command of the pushed watch message.
    pub command: u8,
    /// Copies injected into every matching reply batch.
    pub count: u32,
}

impl InjectedPush {
    /// One copy of `push` after every reply to `request`.
    #[must_use]
    pub const fn new(request: (u8, u8), push: (u8, u8)) -> Self {
        Self {
            request_service: request.0,
            request_command: request.1,
            service: push.0,
            command: push.1,
            count: 1,
        }
    }

    /// Sets how many copies every matching reply batch carries.
    #[must_use]
    pub const fn with_count(mut self, count: u32) -> Self {
        self.count = count;
        self
    }
}

/// A connection stage a [`LinkFault`] can end the link after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkStage {
    /// `01/01` link parameters.
    LinkParameters,
    /// `01/16` device status.
    DeviceStatus,
    /// `01/33` security negotiation.
    Negotiation,
    /// Any HiChain classic, Lite or legacy authentication command.
    Authentication,
    /// The `01/02`/`01/03`/`01/37` capability discovery.
    Capabilities,
    /// The `1a/05` account submission.
    Account,
    /// Any other post-authentication command, including the first area read.
    Session,
}

impl LinkStage {
    /// The stage a host request belongs to.
    #[must_use]
    pub fn of(service: u8, command: u8) -> Self {
        match (service, command) {
            (crate::auth::SERVICE, crate::auth::LINK_PARAMETERS) => Self::LinkParameters,
            (crate::auth::SERVICE, crate::auth::DEVICE_STATUS) => Self::DeviceStatus,
            (crate::auth::SERVICE, crate::auth::SECURITY_NEGOTIATION) => Self::Negotiation,
            (crate::auth::SERVICE, 0x2c | 0x13 | 0x28 | 0x0e | 0x0f) => Self::Authentication,
            (0x01, 0x02 | 0x03 | 0x37) => Self::Capabilities,
            (ACCOUNT_SERVICE, ACCOUNT_COMMAND) => Self::Account,
            _ => Self::Session,
        }
    }
}

/// Where a virtual watch drops its link.
///
/// Every fault is deterministic: it depends only on the bytes and commands this connection
/// received, never on the clock. A drop closes the link after the reply already produced for the
/// triggering request, so the host sees the reply and then a clean end of stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkFault {
    /// Deliver at most this many host-to-watch bytes, then close. The tail of the crossing write is
    /// lost, so a partial frame can reach the watch, exactly like a cut RFCOMM link.
    AfterBytes(usize),
    /// Reply to this many decoded host messages, then close.
    AfterFrames(u32),
    /// Reply to the first request of this stage, then close.
    AfterStage(LinkStage),
}

/// The one-shot corruption a virtual watch applies to its first reply batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyFault {
    /// Write only this many bytes of the batch and then go silent. The link stays open, so the host
    /// must reach its own deadline instead of seeing end of stream.
    Truncate(usize),
    /// Write the batch, then write it again.
    Duplicate,
}

/// Where an unsolicited `37/02` DataSync push lands relative to the session reply it accompanies.
///
/// The push is a well-formed message the host must skip without answering. The default (no fault)
/// is no push at all, and [`InjectedPush`] keeps its own placement for named requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushFault {
    /// The push precedes the reply in the same read batch, so the host sees it while it waits.
    BeforeReply,
    /// The push is held and prepended to the next session reply batch.
    NextBatch,
}

/// Handshake commands the HiChain classic peer answers on service `0x01`.
const AUTH_COMMANDS: [u8; 8] = [0x01, 0x0e, 0x0f, 0x13, 0x16, 0x28, 0x2c, 0x33];

/// An authentication peer plus the transaction key only the engine needs.
///
/// [`AuthPeer`] exposes the redacted [`SessionKey`] contract; the engine must configure the
/// envelope with the lane's real credential length (32 bytes for classic HiChain, 16 for Lite).
trait EngineAuthPeer: AuthPeer + SessionCredential + Send {}

impl EngineAuthPeer for HiChainClassicPeer {}
impl EngineAuthPeer for HiChainLitePeer {}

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
    /// Raw files from one local `fetch` run to serve instead of the generated ones.
    ///
    /// When set, the run's `since`/`until` window also replaces [`SimConfig::now`] so the
    /// generated areas are dated like the replayed capture.
    pub replay: Option<Arc<ReplayStore>>,
    /// Unsolicited `37/01` pushes injected during a music upload; `None` sends none.
    pub upload_pushes: Option<UploadPushes>,
    /// Arbitrary unsolicited pushes injected into named request reply batches.
    ///
    /// Each [`InjectedPush`] names the request (`25/04`/`25/05` for the music reads) and the
    /// pushed service/command (`34/01`, `37/02`, …). Empty by default, so every fixture stays
    /// byte-identical.
    pub injected_pushes: Vec<InjectedPush>,
    /// Ends an upload connection the way the Fit 4 does; `None` serves the whole file.
    pub upload_cutoff: Option<UploadCutoff>,
    /// How a second `28/02` for a cut upload is answered; `None` behaves like a watch that
    /// forgot the partial file.
    pub upload_resume: Option<UploadResume>,
    /// `28/04` unit size and `28/05` request size the virtual watch uses.
    ///
    /// `None` keeps the synthetic 4,096-byte pair; [`UploadRound::FIT_4`] asks for 8 × 935 like the
    /// live Fit 4, so a test can compare the batched and sequential writes on the real round shape.
    pub upload_round: Option<UploadRound>,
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
    /// The event alarms `08/03` reports and `08/01` replaces.
    ///
    /// Empty is the observed Fit 4. Tests seed items to prove a one-alarm write preserves its
    /// siblings and their unknown fields.
    pub event_alarms: Vec<crate::areas::other::EventAlarmModel>,
    /// What a valid `08/01` does (see [`other::AlarmWriteModel`]).
    pub alarm_write: crate::areas::other::AlarmWriteModel,
    /// Whether `01/03` advertises `08/01`. The observed Fit 4 command table does; a test turns it
    /// off to prove the client's write gate fails closed.
    pub alarm_write_advertised: bool,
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
    /// Models the Fit 4 ignoring a request it does not implement (the init chain moves on after a
    /// step timeout). `None` answers everything, the default.
    pub ignore_command: Option<(u8, u8)>,
    /// Unsolicited `37/01`/`37/02` pushes injected into every handshake reply batch.
    ///
    /// Models the watch that sends DataSync pushes before the session key exists
    /// (`docs/data/fit4-observed.md` quirk 14). `None` sends none, the default.
    pub auth_pushes: Option<AuthPushes>,
    /// What the `1a/05` reply body carries.
    ///
    /// The live reply was never captured, so the default is an empty body. A diagnostic evidence
    /// run arms [`AccountReplyModel::Synthetic`] to prove the bundle records a reply's tags,
    /// lengths and value classes; the fake bytes are placeholders, not watch data.
    pub account_reply: crate::areas::other::AccountReplyModel,
    /// Ends the link after a byte, frame or stage threshold; `None` keeps it open.
    ///
    /// The named scenarios arm it with their own preset; a config-driven test sets any threshold
    /// it needs.
    pub link_fault: Option<LinkFault>,
    /// Corrupts the first reply batch with a truncated or duplicated write.
    pub reply_fault: Option<ReplyFault>,
    /// Moves the scenario's unsolicited push before the reply or into the next batch.
    pub push_fault: Option<PushFault>,
    /// Whether a HiChain Lite watch already holds this host's 16-byte bonded credential.
    ///
    /// Only the `hichain-lite` scenario reads it. A first bind needs `false` (the watch reports
    /// bond status `0x00` and the client sends `01/0e`); a reconnect needs `true` (status `0x01`),
    /// because the Lite flow refuses the opposite status for each intent.
    pub bonded: bool,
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
            injected_pushes: Vec::new(),
            upload_cutoff: None,
            upload_resume: None,
            upload_round: None,
            music_metadata_timing: MusicMetadataTiming::default(),
            music_stored_name: MusicStoredName::default(),
            music_library: crate::areas::other::MusicLibraryModel::default(),
            music_operation_echo: crate::areas::other::MusicOperationEcho::default(),
            music_page_fault: crate::areas::other::MusicPageFault::default(),
            watchface_operation: crate::areas::other::WatchfaceOperationModel::default(),
            watchface_reread_fault: false,
            watchfaces: crate::areas::other::watchfaces(),
            event_alarms: Vec::new(),
            alarm_write: crate::areas::other::AlarmWriteModel::default(),
            alarm_write_advertised: true,
            session_limit: None,
            ignore_command: None,
            auth_pushes: None,
            account_reply: crate::areas::other::AccountReplyModel::default(),
            link_fault: None,
            reply_fault: None,
            push_fault: None,
            bonded: false,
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
            .field("injected_pushes", &self.injected_pushes)
            .field("upload_cutoff", &self.upload_cutoff)
            .field("upload_resume", &self.upload_resume)
            .field("upload_round", &self.upload_round)
            .field("music_metadata_timing", &self.music_metadata_timing)
            .field("music_stored_name", &self.music_stored_name)
            .field("music_library", &self.music_library)
            .field("music_operation_echo", &self.music_operation_echo)
            .field("music_page_fault", &self.music_page_fault)
            .field("watchface_operation", &self.watchface_operation)
            .field("watchface_reread_fault", &self.watchface_reread_fault)
            .field("watchfaces", &self.watchfaces.len())
            .field("event_alarms", &self.event_alarms.len())
            .field("alarm_write", &self.alarm_write)
            .field("alarm_write_advertised", &self.alarm_write_advertised)
            .field("session_limit", &self.session_limit)
            .field("ignore_command", &self.ignore_command)
            .field("auth_pushes", &self.auth_pushes)
            .field("account_reply", &self.account_reply)
            .field("link_fault", &self.link_fault)
            .field("reply_fault", &self.reply_fault)
            .field("push_fault", &self.push_fault)
            .field("bonded", &self.bonded)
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

    /// Ends a connection after `commands` served post-authentication commands unless `1a/05`
    /// arrived on it (see [`SimConfig::session_limit`]).
    #[must_use]
    pub fn with_session_limit(mut self, commands: u32) -> Self {
        self.session_limit = Some(commands);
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

    /// Sets what the `1a/05` reply body carries (see [`SimConfig::account_reply`]).
    #[must_use]
    pub const fn with_account_reply(
        mut self,
        model: crate::areas::other::AccountReplyModel,
    ) -> Self {
        self.account_reply = model;
        self
    }

    /// Ends the link after the configured threshold (see [`LinkFault`]).
    #[must_use]
    pub const fn with_link_fault(mut self, fault: LinkFault) -> Self {
        self.link_fault = Some(fault);
        self
    }

    /// Corrupts the first reply batch (see [`ReplyFault`]).
    #[must_use]
    pub const fn with_reply_fault(mut self, fault: ReplyFault) -> Self {
        self.reply_fault = Some(fault);
        self
    }

    /// Moves the scenario's unsolicited push (see [`PushFault`]).
    #[must_use]
    pub const fn with_push_fault(mut self, fault: PushFault) -> Self {
        self.push_fault = Some(fault);
        self
    }

    /// Marks the HiChain Lite watch as already bonded to this host (see [`SimConfig::bonded`]).
    #[must_use]
    pub const fn with_bonded(mut self, bonded: bool) -> Self {
        self.bonded = bonded;
        self
    }

    /// Fills in the fault a named scenario plays.
    ///
    /// An option the caller already set always wins, so a test can start from a scenario and
    /// tighten one fault without losing the others. Called by [`SimWatch::new`], which means the
    /// helper and the fixture export get the same behaviour without a second code path.
    fn with_scenario_defaults(mut self) -> Self {
        match self.scenario {
            Scenario::DropAfterLinkParameters => {
                self.link_fault
                    .get_or_insert(LinkFault::AfterStage(LinkStage::LinkParameters));
            }
            Scenario::DropMidHandshake => {
                self.link_fault
                    .get_or_insert(LinkFault::AfterBytes(DROP_MID_HANDSHAKE_BYTES));
            }
            Scenario::DropAfterFirstRead => {
                self.link_fault
                    .get_or_insert(LinkFault::AfterStage(LinkStage::Session));
            }
            Scenario::TruncatedReply => {
                self.reply_fault
                    .get_or_insert(ReplyFault::Truncate(TRUNCATED_REPLY_BYTES));
            }
            Scenario::DuplicatedReply => {
                self.reply_fault.get_or_insert(ReplyFault::Duplicate);
            }
            Scenario::PushesBeforeReply => {
                self.push_fault.get_or_insert(PushFault::BeforeReply);
            }
            Scenario::PushesNextBatch => {
                self.push_fault.get_or_insert(PushFault::NextBatch);
            }
            Scenario::SessionCut => {
                self.session_limit.get_or_insert(SESSION_CUT_COMMANDS);
            }
            _ => {}
        }
        self
    }

    /// Serves one local run's raw files instead of the generated ones.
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

    /// Injects arbitrary unsolicited pushes into named request reply batches.
    ///
    /// Each [`InjectedPush`] names the host request whose batch carries the push and the pushed
    /// service/command, so a test reproduces one live interleaving exactly. Empty by default.
    #[must_use]
    pub fn with_injected_pushes(mut self, pushes: Vec<InjectedPush>) -> Self {
        self.injected_pushes = pushes;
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

    /// Sets the `28/04` unit size and `28/05` request size, see [`UploadRound`].
    ///
    /// [`UploadRound::FIT_4`] makes the virtual watch ask for 8 × 935-byte rounds like the live
    /// Fit 4; the default stays the synthetic 4,096-byte pair so existing fixtures do not change.
    #[must_use]
    pub const fn with_upload_round(mut self, round: UploadRound) -> Self {
        self.upload_round = Some(round);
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

    /// Replaces the event alarms `08/03` reports and `08/01` replaces.
    #[must_use]
    pub fn with_event_alarms(mut self, alarms: Vec<crate::areas::other::EventAlarmModel>) -> Self {
        self.event_alarms = alarms;
        self
    }

    /// Sets what a valid `08/01` does (see [`other::AlarmWriteModel`]).
    #[must_use]
    pub const fn with_alarm_write(mut self, model: crate::areas::other::AlarmWriteModel) -> Self {
        self.alarm_write = model;
        self
    }

    /// Whether `01/03` advertises the `08/01` event-alarm write.
    #[must_use]
    pub const fn with_alarm_write_advertised(mut self, advertised: bool) -> Self {
        self.alarm_write_advertised = advertised;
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
    peer: Box<dyn EngineAuthPeer>,
    link_parameters: crate::auth::LinkParametersReply,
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
    /// Arbitrary unsolicited pushes sent with request replies, for
    /// [`SimConfig::injected_pushes`].
    injected_pushes_sent: u32,
    /// Host-to-watch bytes delivered so far, for [`LinkFault::AfterBytes`].
    bytes_received: usize,
    /// Decoded host messages answered so far, for [`LinkFault::AfterFrames`].
    frames_received: u32,
    /// Pushes held for the next reply batch, for [`PushFault::NextBatch`].
    pending_pushes: Vec<Message>,
    /// True once the one-shot [`ReplyFault`] was applied.
    reply_fault_used: bool,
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
        let config = config.with_scenario_defaults();
        // The scenario can negotiate a different LinkParams reply (HiChain Lite). Every later use
        // — the peer, the envelope and the slice size — reads this effective value.
        let link_parameters = config
            .scenario
            .apply_to_link_parameters(config.link_parameters);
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
        if !config.alarm_write_advertised
            && let Some(commands) = dataset.capabilities.commands.get_mut(&0x08)
        {
            commands.remove(&0x01);
        }
        let dataset = Arc::new(dataset);
        let peer = auth_peer(&config, link_parameters);
        let responders = responders(Arc::clone(&dataset), &config);
        let slice_size = link_parameters.slice_size;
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
        Self {
            config,
            dataset,
            peer,
            link_parameters,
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
            account_submitted: false,
            account_pushes_sent: 0,
            sealed_on_plaintext_model: false,
            auth_pushes_sent: 0,
            injected_pushes_sent: 0,
            bytes_received: 0,
            frames_received: 0,
            pending_pushes: Vec::new(),
            reply_fault_used: false,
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
            let method = watch.link_parameters.encryption_method.unwrap_or(0);
            watch.cipher = Some(EnvelopeCipher::new(
                key.to_vec(),
                method,
                watch.link_parameters.support_type,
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

    /// Arbitrary unsolicited pushes this connection sent with request replies.
    ///
    /// Zero unless the test armed [`SimConfig::injected_pushes`].
    #[must_use]
    pub fn injected_pushes_sent(&self) -> u32 {
        self.injected_pushes_sent
    }

    /// Post-authentication commands the engine answered, in arrival order.
    ///
    /// Handshake commands are not listed. This is what a test needs to prove an ordering.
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

    /// The event alarms this connection holds after any `08/01` writes.
    #[must_use]
    pub fn event_alarms(&self) -> &[areas::other::EventAlarmModel] {
        self.other.event_alarms()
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

        // A byte-budget drop keeps at most the prefix that fits: the rest of the crossing write is
        // lost, exactly like a link that dies mid-frame.
        let mut bytes = bytes;
        let mut byte_cut = false;
        if let Some(LinkFault::AfterBytes(limit)) = self.config.link_fault {
            let remaining = limit.saturating_sub(self.bytes_received);
            if remaining <= bytes.len() {
                bytes = &bytes[..remaining];
                byte_cut = true;
            }
            self.bytes_received = self.bytes_received.saturating_add(bytes.len());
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
            self.frames_received = self.frames_received.saturating_add(1);
            let stage = LinkStage::of(request.service, request.command);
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
            let frame_cut = matches!(
                self.config.link_fault,
                Some(LinkFault::AfterFrames(frames)) if self.frames_received >= frames
            );
            let stage_cut = matches!(
                self.config.link_fault,
                Some(LinkFault::AfterStage(cut)) if cut == stage
            );
            if batch.close || frame_cut || stage_cut {
                self.closed = true;
                return Ok(SimOutput::closing(output));
            }
        }
        if byte_cut {
            self.closed = true;
            return Ok(SimOutput::closing(output));
        }
        Ok(SimOutput {
            bytes: self.apply_reply_fault(output),
            closed: false,
        })
    }

    /// Applies the one-shot [`ReplyFault`] to a non-empty batch.
    fn apply_reply_fault(&mut self, mut bytes: Vec<u8>) -> Vec<u8> {
        if self.reply_fault_used || bytes.is_empty() {
            return bytes;
        }
        let Some(fault) = self.config.reply_fault else {
            return bytes;
        };
        self.reply_fault_used = true;
        match fault {
            ReplyFault::Truncate(length) => {
                bytes.truncate(length);
                bytes
            }
            ReplyFault::Duplicate => {
                let copy = bytes.clone();
                bytes.extend_from_slice(&copy);
                bytes
            }
        }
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
        match self.config.intent {
            Some(intent) => policy::is_allowed(intent, service, command, direction),
            None => {
                policy::is_allowed(Intent::Probe, service, command, direction)
                    || policy::is_allowed(Intent::Pair, service, command, direction)
                    || policy::is_allowed(Intent::UploadMusic, service, command, direction)
                    || policy::is_allowed(Intent::MusicManage, service, command, direction)
                    || policy::is_allowed(Intent::WatchfaceManage, service, command, direction)
                    || Area::ALL.into_iter().any(|area| {
                        policy::is_allowed(Intent::Fetch(area), service, command, direction)
                    })
            }
        }
    }

    /// The HiChain classic handshake.
    fn dispatch_auth(&mut self, request: &Message) -> Result<Batch, EngineError> {
        let mut replies = self.peer.handle(request)?;
        // The link reply fixes the slice size every later reply is framed at.
        if request.command == crate::auth::LINK_PARAMETERS {
            self.slice_size = self.link_parameters.slice_size;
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
            // profile sets `transactions_encrypted = false`.
            return Ok(());
        }
        let Some(key) = self.peer.session_credential() else {
            return Ok(());
        };
        let method = self.link_parameters.encryption_method.unwrap_or(0);
        self.cipher = Some(EnvelopeCipher::new(
            key.to_vec(),
            method,
            self.link_parameters.support_type,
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

        let mut replies = if self.session_limit_cut(&message) {
            self.session_limit_replies(&message)
        } else if self.config.ignore_command == Some((message.service, message.command)) {
            Vec::new()
        } else {
            self.answer(&message)
        };
        let delayed = std::mem::take(&mut self.pending_pushes);
        self.injected_pushes_sent = self
            .injected_pushes_sent
            .saturating_add(u32::try_from(delayed.len()).unwrap_or(u32::MAX));
        replies.splice(0..0, delayed);
        self.apply_scenario_push(&mut replies);
        let close = self.apply_drop_mid_file(&message, &mut replies);
        self.inject_upload_pushes(&message, &mut replies);
        self.inject_unsolicited(&message, &mut replies);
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
            // The host's `01/10` answer is not answered either.
            return Vec::new();
        }
        if request.service == DATASYNC_SERVICE && request.command == DATASYNC_CONFIG_COMMAND {
            // The host's `37/01` answer to the watch's own config request; the watch records it and
            // says nothing back (`SendDataSyncConfigCommand` sets `addToResponse = false`).
            return Vec::new();
        }
        if request.service == ACCOUNT_SERVICE && request.command == ACCOUNT_COMMAND {
            // The reply itself was never captured (`docs/fit4-connection-flow.md`, open points),
            // so the default answer is an empty TLV body plus the two pushes the Fit 4 sends in
            // the same batch. Documented as a gap in `docs/sim.md`; a diagnostic evidence run can
            // arm a synthetic body to prove the bundle records its shape.
            let mut replies = vec![Message::new(
                ACCOUNT_SERVICE,
                ACCOUNT_COMMAND,
                other::account_reply_body(self.config.account_reply),
            )];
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
        self.config.upload_cutoff.is_some() || self.config.session_limit.is_some()
    }

    /// Adds the configured unsolicited `37/01` pushes to the batch answering `request`.
    ///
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

    /// Appends the configured arbitrary pushes to the batch answering `request`.
    ///
    /// The message travels sealed in the same batch as the reply, exactly like the live watch's
    /// unprompted pushes, and the host must skip it without answering. Nothing is injected unless
    /// [`SimConfig::injected_pushes`] names this request.
    fn inject_unsolicited(&mut self, request: &Message, replies: &mut Vec<Message>) {
        let mut pushed = 0_u32;
        for injection in &self.config.injected_pushes {
            if injection.request_service != request.service
                || injection.request_command != request.command
            {
                continue;
            }
            for _ in 0..injection.count {
                replies.push(Message::new(
                    injection.service,
                    injection.command,
                    INJECTED_PUSH_PAYLOAD.to_vec(),
                ));
                pushed = pushed.saturating_add(1);
            }
        }
        self.injected_pushes_sent = self.injected_pushes_sent.saturating_add(pushed);
    }

    /// Places the scenario's unsolicited `37/02` push relative to this reply batch.
    ///
    /// `BeforeReply` inserts it at the front of the batch the host is already waiting on;
    /// `NextBatch` holds it until the next session request, which is what a watch that interleaves
    /// a delayed push looks like. Both travel sealed with the batch they join.
    fn apply_scenario_push(&mut self, replies: &mut Vec<Message>) {
        let Some(fault) = self.config.push_fault else {
            return;
        };
        // A host answer (`01/10`, the `37/01` reply) is not a watch reply batch; a real watch does
        // not start its push stream because the host answered one of its requests.
        if replies.is_empty() {
            return;
        }
        let push = Message::new(
            PUSH_FAULT_PUSH.0,
            PUSH_FAULT_PUSH.1,
            INJECTED_PUSH_PAYLOAD.to_vec(),
        );
        match fault {
            PushFault::BeforeReply => {
                replies.insert(0, push);
                self.injected_pushes_sent = self.injected_pushes_sent.saturating_add(1);
            }
            PushFault::NextBatch => self.pending_pushes.push(push),
        }
    }
}

/// Inserts `pushes` into `replies` at `index`, keeping the order of the existing messages.
fn insert_pushes(replies: &mut Vec<Message>, index: usize, pushes: Vec<Message>) {
    let tail = replies.split_off(index);
    replies.extend(pushes);
    replies.extend(tail);
}

/// True when `request` belongs to the classic HiChain handshake.
fn is_auth_command(request: &Message) -> bool {
    request.service == crate::auth::SERVICE && AUTH_COMMANDS.contains(&request.command)
}

/// The authentication peer this connection plays.
///
/// Only `hichain-lite` selects the Lite peer; every other scenario keeps the classic peer, so the
/// Fit 4 and MagicWatch 2 transcripts are unchanged.
fn auth_peer(
    config: &SimConfig,
    link_parameters: crate::auth::LinkParametersReply,
) -> Box<dyn EngineAuthPeer> {
    if config.scenario == Scenario::HiChainLite {
        return Box::new(HiChainLitePeer::new(
            HiChainLiteConfig {
                link_parameters,
                device_status: 0x00,
                pin: Pin::new(config.pin.clone()),
                // A first bind needs `0x00` (the client then sends `01/0e`); a watch that already
                // holds this host's credential reports `0x01`.
                bond_status: u8::from(config.bonded),
                bond_counter: 0x0000_0007,
            },
            SeededRandom::from_u64(config.seed),
        ));
    }
    Box::new(HiChainClassicPeer::new(
        peer_config(config, link_parameters),
        SeededRandom::from_u64(config.seed),
    ))
}

/// Auth peer configuration for one scenario.
fn peer_config(
    config: &SimConfig,
    link_parameters: crate::auth::LinkParametersReply,
) -> HiChainClassicConfig {
    let pinned = || Some(Pin::new(config.pin.clone()));
    let base = HiChainClassicConfig {
        link_parameters,
        pin: None,
        ..HiChainClassicConfig::default()
    };
    match config.scenario {
        Scenario::FirstBind => HiChainClassicConfig {
            pin: pinned(),
            // The engine has no memory between processes. Issue the same fixed token the bound
            // scenarios store, so `pair --sim first-bind` followed by a `--sim default` read
            // reconnects exactly as a watch that kept the credential would.
            issued_auth_token: Some(config.stored_token),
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
        | Scenario::UnknownModel
        | Scenario::HiChainLite
        | Scenario::DropAfterLinkParameters
        | Scenario::DropMidHandshake
        | Scenario::DropAfterFirstRead
        | Scenario::TruncatedReply
        | Scenario::DuplicatedReply
        | Scenario::PushesBeforeReply
        | Scenario::PushesNextBatch
        | Scenario::SessionCut => HiChainClassicConfig {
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
            .with_upload_round(config.upload_round.unwrap_or_default())
            .with_music_metadata(config.music_metadata_timing, config.music_stored_name)
            .with_music_library(config.music_library.clone())
            .with_music_operation_echo(config.music_operation_echo)
            .with_music_page_fault(config.music_page_fault)
            .with_watchfaces(config.watchfaces.clone())
            .with_watchface_operation(config.watchface_operation)
            .with_watchface_reread_fault(config.watchface_reread_fault)
            .with_event_alarms(config.event_alarms.clone())
            .with_alarm_write(config.alarm_write),
    )
}

//! Request/response engine wiring auth peers and area responders.
//!
//! One [`SimWatch`] is one virtual watch on one byte link. It decodes frames at the
//! negotiated slice size, runs the model's authentication peer (classic HiChain, HiChain Lite or
//! the legacy digest), then opens the transaction envelope with the peer's session key and
//! dispatches each decrypted request to the area responders. Replies are sealed when the request
//! was sealed, and the documented unsolicited pushes travel in the same batch as the reply they
//! follow (`docs/fit4-connection-flow.md`, "Unsolicited pushes arrive in the same read batch").
//!
//! Every host-to-watch command passes `huabridge_proto::policy::is_allowed` first. A refused command
//! is recorded in [`SimWatch::violations`] and closes the link, which is what the tests in the
//! other crates assert against.
//!
//! The engine is deliberately synchronous: it consumes bytes and returns the bytes to write. The
//! async shells around it live in [`crate::transport`] and in `huabridge-sim-helper`.

mod auth;
mod config;
mod faults;
mod session;
mod upload;

pub use self::auth::AuthPushes;
pub use self::config::{
    DEFAULT_NOW_EPOCH, DEFAULT_PIN, DEFAULT_SEED, DEFAULT_STORED_TOKEN, SimConfig,
};
pub use self::faults::{InjectedPush, LinkFault, LinkStage, PushFault, ReplyFault, Violation};
pub use self::upload::{
    MusicMetadataTiming, MusicStoredName, UPLOAD_PUSH_COMMAND, UPLOAD_PUSH_PAYLOAD,
    UPLOAD_PUSH_SERVICE, UploadCarry, UploadCutoff, UploadPushPoint, UploadPushes, UploadResume,
    UploadResumeMode, UploadRound,
};

use std::sync::Arc;

use rand::SeedableRng;
use rand_chacha::ChaCha20Rng;
use thiserror::Error;

use huabridge_proto::ProtoError;
use huabridge_proto::crypto::envelope::{EnvelopeCipher, EnvelopeError};
use huabridge_proto::crypto::random::SeededRandom;
use huabridge_proto::frame::{FrameDecoder, encode as encode_frames};
use huabridge_proto::message::Message;
use huabridge_proto::policy::{self, Area, Direction, Intent};

use crate::areas::{
    self, activity::ActivityResponder, capabilities::CapabilitiesResponder,
    device::DeviceResponder, files::FilesResponder, other::OtherResponder, p2p::P2pResponder,
    sleep::SleepResponder, workouts::WorkoutsResponder,
};
use crate::dataset::SimDataset;
use crate::{PeerState, Scenario, SessionKey, SimContext, SimError, SimModel};

use self::auth::{EngineAuthPeer, auth_peer, is_auth_command};
use self::session::responders;

/// Service of the account command, answered by the engine rather than an area responder.
const ACCOUNT_SERVICE: u8 = 0x1a;
/// Command of the account command (`docs/fit4-connection-flow.md` step 8).
const ACCOUNT_COMMAND: u8 = 0x05;

/// `37/02` DataSync event push.
const DATASYNC_EVENT_COMMAND: u8 = 0x02;
/// Service of the DataSync family (`DataSync.id`).
pub const DATASYNC_SERVICE: u8 = 0x37;
/// Command of `DataSync.ConfigCommand`, the config request the Fit 4 repeats.
pub const DATASYNC_CONFIG_COMMAND: u8 = 0x01;

/// Dummy body of an arbitrary injected push.
///
/// Like [`UPLOAD_PUSH_PAYLOAD`], one empty TLV field keeps the synthetic message well formed. The
/// host must skip it without parsing; the live body was never captured.
pub const INJECTED_PUSH_PAYLOAD: [u8; 2] = [0x01, 0x00];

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
    /// True once this connection received the `01/05` set-time a legacy `pair` sends.
    time_set: bool,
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
            time_set: false,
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
                watch.link_parameters.support_type.unwrap_or_default(),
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

    /// True when this connection received the one `01/05` set-time a legacy `pair` sends.
    #[must_use]
    pub fn time_set(&self) -> bool {
        self.time_set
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
}

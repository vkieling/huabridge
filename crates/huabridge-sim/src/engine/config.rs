//! [`SimConfig`] and the defaults every scenario starts from.

use std::sync::Arc;

use chrono::{DateTime, Utc};

use huabridge_proto::policy::Intent;

use crate::replay::ReplayStore;
use crate::{Scenario, SimModel};

use super::{
    AuthPushes, InjectedPush, LinkFault, LinkStage, MusicMetadataTiming, MusicStoredName,
    PushFault, ReplyFault, UploadCutoff, UploadPushPoint, UploadPushes, UploadResume, UploadRound,
};

/// Seed every repeatable run uses unless the caller overrides it.
pub const DEFAULT_SEED: u64 = 0x5eed_f17a;
/// Wall clock every repeatable run uses unless the caller overrides it:
/// 2023-11-14T22:13:20Z.
pub const DEFAULT_NOW_EPOCH: i64 = 1_700_000_000;
/// PIN the `first-bind` and `bad-proof` scenarios display. Obviously fake.
pub const DEFAULT_PIN: &[u8] = b"123456";
/// Verified `authToken` the bound scenarios accept. Obviously fake.
pub const DEFAULT_STORED_TOKEN: [u8; 32] = [0x5a; 32];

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

/// Configuration for one virtual watch.
#[derive(Clone)]
pub struct SimConfig {
    /// Watch model to play.
    ///
    /// [`SimModel::WatchFit4`] is the verified default and keeps every exported fixture
    /// byte-identical. [`SimModel::MagicWatch2`] changes the identity, LinkParams reply, capability
    /// map, dataset size, authentication path and transaction encryption. Use
    /// [`SimConfig::with_model`] so the link parameters change with the model.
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
    /// What a valid `08/01` does (see [`other::AlarmWriteModel`](crate::areas::other::AlarmWriteModel)).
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
    /// tighten one fault without losing the others. Called by [`SimWatch::new`](super::SimWatch::new), which means the
    /// helper and the fixture export get the same behaviour without a second code path.
    pub(super) fn with_scenario_defaults(mut self) -> Self {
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

    /// Sets what a valid `08/01` does (see [`other::AlarmWriteModel`](crate::areas::other::AlarmWriteModel)).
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

//! Connect, authenticate and capability-discovery orchestration.
//!
//! Port of `WatchConnection.open` (`macos/Sources/HuaweiFitCLI/WatchConnection.swift`),
//! `WatchConnectionError`, `HuaweiAuthenticationCoordinator.authenticate` and
//! `HuaweiAuthenticatedConnection` (`macos/Sources/HuaweiWatchCore/HuaweiPairingCoordinator.swift`),
//! and `HuaweiSameAccountPairingFlow.submitSameAccount`. The sequence is the one documented in
//! `docs/fit4-connection-flow.md`:
//!
//! link parameters → device status → security negotiation → intent choice → B2 state machine →
//! encrypted capability discovery → account submission.
//!
//! The intent is chosen from the credential state, as the Swift CLI does: a verified credential
//! reconnects, a pending one resumes the bind, nothing stored starts a first bind — and a first
//! bind runs only when the caller asked for `pair` and confirmed it. `fetch` never binds and never
//! fetches a PIN.
//!
//! Every authenticated connection submits the account (`1a/05`) after capability discovery, exactly
//! as Gadgetbridge's `SendExtendedAccountRequest` does: its absence was the Fit 4's ~26 s
//! connection cut (`docs/data/fit4-observed.md` quirk 8). `HUAWEI_FIT_SUBMIT_ACCOUNT=0` turns the
//! step off for diagnostics. A `pair` run keeps its own submission and never sends it twice.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use thiserror::Error;
use tokio::time::Instant;

use huabridge_devices::profile::DeviceProfile;
use huabridge_proto::ProtoError;
use huabridge_proto::auth::hichain_classic::{
    self as classic, ClassicError, ClassicFlow, ClassicProgress,
};
use huabridge_proto::auth::hichain_lite::{LiteError, LiteFlow, LiteProgress};
use huabridge_proto::auth::legacy::{
    self as legacy_auth, LegacyBondPolicy, LegacyError, LegacyFlow, LegacyProgress,
};
use huabridge_proto::auth::path::{
    AuthEvent, AuthPath, AuthenticationMode, PairingIntent, PathError, select,
};
use huabridge_proto::codec::account::{self, AccountCommandError};
use huabridge_proto::codec::alarms as alarms_codec;
use huabridge_proto::codec::apps as apps_codec;
use huabridge_proto::codec::capabilities::ExpandedCapability;
use huabridge_proto::codec::contacts as contacts_codec;
use huabridge_proto::codec::device as device_codec;
use huabridge_proto::codec::link::{self as link_codec, LinkParameters};
use huabridge_proto::codec::music as music_codec;
use huabridge_proto::codec::security::{self as security, SecurityError};
use huabridge_proto::codec::watchface as watchface_codec;
use huabridge_proto::codec::workout as workout_codec;
use huabridge_proto::crypto::primitives::{AuthToken, SessionKey};
use huabridge_proto::crypto::random::{OsRandom, SecureRandom};
use huabridge_proto::message::Message;
use huabridge_proto::policy::{self, Area, DataSyncReply, Intent};
use huabridge_proto::tlv::Tlv;
use huabridge_transport::{DynTransport, Transport, TransportError};

use crate::account::{Account, AccountError};
use crate::capabilities::{self, DiscoveryError, SessionCapabilities};
use crate::channel::{Channel, ChannelError, EncryptedChannel, EncryptedRequest, Request};
use crate::clock::Clock;
use crate::credentials::{
    ClientIdentity, CredentialLifecycle, CredentialLifecycleError, CredentialStore,
    PromotionEvidence,
};

/// Default per-request deadline, matching the Swift CLI's `--timeout` default.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
/// Default overall deadline: the per-request budget plus the 60 s on-watch confirmation window
/// Gadgetbridge allows (`WatchConnection.open`).
pub const DEFAULT_OVERALL_TIMEOUT: Duration = Duration::from_secs(90);

/// What the caller asked the session to do.
///
/// The Swift CLI models the same choice as two arguments: `allowBind` and the pairing consent flag.
/// Here the confirmation is part of the intent, so a `Pair` that may not bind cannot be
/// constructed by accident.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionIntent {
    /// `pair`: bind when needed and submit the account id.
    Pair(BindConsent),
    /// `fetch`: reconnect with a verified credential only.
    Fetch(Area),
    /// `upload-music`: reconnect with a verified credential and write one music file.
    UploadMusic,
    /// `delete-music`: reconnect with a verified credential and delete watch playlists and songs.
    MusicManage,
    /// `watchfaces activate|delete`: reconnect with a verified credential, read the installed
    /// faces and send one `27/03` operation.
    WatchfaceManage,
}

/// Explicit consent for a first bind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindConsent {
    /// The caller confirmed the same-account pairing prompt.
    Confirmed,
    /// The caller refused; a bind is an error, a reconnect is still allowed.
    Refused,
}

impl SessionIntent {
    /// The policy intent every outgoing command is checked against.
    #[must_use]
    pub const fn policy_intent(self) -> Intent {
        match self {
            Self::Pair(_) => Intent::Pair,
            Self::Fetch(area) => Intent::Fetch(area),
            Self::UploadMusic => Intent::UploadMusic,
            Self::MusicManage => Intent::MusicManage,
            Self::WatchfaceManage => Intent::WatchfaceManage,
        }
    }

    /// True for a read-only session, which tolerates unsolicited pushes at any point.
    #[must_use]
    pub const fn is_read_only(self) -> bool {
        matches!(self, Self::Fetch(_))
    }

    /// The CLI name of the intent.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pair(_) => "pair",
            Self::Fetch(_) => "fetch",
            Self::UploadMusic => "upload-music",
            Self::MusicManage => "delete-music",
            Self::WatchfaceManage => "manage-watchface",
        }
    }
}

/// A successful stage, named like `HuaweiPairingStage` (`HuaweiPairingCoordinator.swift`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectStage {
    /// `01/01` link parameters.
    LinkParameters,
    /// `01/16` device status.
    DeviceStatus,
    /// `01/33` security negotiation.
    Negotiation,
    /// The B2 authentication state machine.
    Authenticating,
    /// Encrypted capability discovery.
    Capabilities,
    /// `1a/05` account submission.
    AccountSubmission,
}

impl std::fmt::Display for ConnectStage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl ConnectStage {
    /// The Swift stage name, used by the CLI's progress lines.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LinkParameters => "linkParameters",
            Self::DeviceStatus => "deviceStatus",
            Self::Negotiation => "negotiation",
            Self::Authenticating => "authenticating",
            Self::Capabilities => "capabilities",
            Self::AccountSubmission => "accountSubmitted",
        }
    }

    /// True for the stages that run before the watch has accepted an authenticated session.
    ///
    /// Capability discovery and the account submission need the transaction key, so a failure
    /// there proves the watch answered and authenticated.
    #[must_use]
    pub const fn is_before_session(self) -> bool {
        matches!(
            self,
            Self::LinkParameters | Self::DeviceStatus | Self::Negotiation | Self::Authenticating
        )
    }
}

/// One structured progress event for the CLI and the desktop app.
///
/// Reasons never carry key material: they are the [`ConnectError`] descriptions, which do not
/// either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressEvent {
    /// A stage started.
    Started(ConnectStage),
    /// A stage finished.
    Finished(ConnectStage),
    /// A stage failed; the session is unusable.
    Failed {
        /// Stage that failed.
        stage: ConnectStage,
        /// Redacted explanation.
        reason: String,
    },
}

/// Receives progress events.
///
/// Port of the `progress: (String) -> Void` closure of the Swift CLI, made explicit so the
/// desktop app can forward the stages as Tauri events.
pub trait ProgressSink: Send {
    /// Records one event.
    fn event(&mut self, event: ProgressEvent);
}

/// A sink that discards every event.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullProgress;

impl ProgressSink for NullProgress {
    fn event(&mut self, _event: ProgressEvent) {}
}

impl ProgressSink for Vec<ProgressEvent> {
    fn event(&mut self, event: ProgressEvent) {
        self.push(event);
    }
}

/// How the session reports the `1a/05` reply.
///
/// Port of `PairingClient.pairSameAccount`'s `accountResponse` strings. The reply was never
/// captured (`docs/fit4-connection-flow.md`, open points), so a well-formed answer is
/// unclassified, not "accepted".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountResponse {
    /// The watch answered with a well-formed TLV body.
    ReceivedButUnclassified,
    /// Authentication succeeded and the credential is stored; only the reply is missing.
    SentNoReplyBeforeTimeout,
}

impl AccountResponse {
    /// The Swift CLI's JSON value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReceivedButUnclassified => "receivedButUnclassified",
            Self::SentNoReplyBeforeTimeout => "sentNoReplyBeforeTimeout",
        }
    }
}

/// The result of `1a/05` during a `pair` run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountSubmissionReport {
    /// What the watch answered.
    pub response: AccountResponse,
}

/// The session failed to connect.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum ConnectError {
    /// No reply arrived for `stage` before its deadline, or the watch dropped the link while a
    /// reply was outstanding (`phone-busy`).
    #[error("the watch did not answer {stage} before the deadline")]
    Timeout {
        /// Stage that timed out.
        stage: ConnectStage,
    },
    /// The channel failed during `stage`.
    #[error("{stage}: {detail}")]
    Channel {
        /// Stage that failed.
        stage: ConnectStage,
        /// Channel failure.
        detail: ChannelError,
    },
    /// The transport failed outside a request.
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// A decoded reply was not valid protocol TLV.
    #[error("{stage}: {detail}")]
    Protocol {
        /// Stage that failed.
        stage: ConnectStage,
        /// Protocol failure.
        detail: ProtoError,
    },
    /// The link parameters carried an unusable support type.
    #[error("Unsupported Huawei authentication support mode 0x{0:02x}.")]
    UnsupportedSupportType(u8),
    /// The link parameters carried no support type at all.
    #[error(
        "Malformed Huawei authentication response: link-parameters response is missing device support type"
    )]
    MissingSupportType,
    /// The link parameters carried no positive slice size.
    #[error(
        "Malformed Huawei authentication response: link-parameters response is missing a positive slice size"
    )]
    MissingSliceSize,
    /// The authentication version is outside `0x01`–`0x04`.
    #[error("Unsupported Huawei authentication version 0x{0:02x}.")]
    UnsupportedAuthenticationVersion(u8),
    /// The encryption method is neither AES-CBC (`0x00`) nor AES-GCM (`0x01`).
    #[error("Unsupported Huawei encryption method 0x{0:02x}.")]
    UnsupportedEncryptionMethod(u8),
    /// The `01/16` device-status or `01/33` negotiation codec failed.
    #[error("{stage}: {detail}")]
    Security {
        /// Stage that failed.
        stage: ConnectStage,
        /// Codec failure.
        detail: SecurityError,
    },
    /// The authentication-path selector refused the negotiated pair.
    #[error(transparent)]
    Path(#[from] PathError),
    /// A B2 authentication state machine failed.
    #[error(transparent)]
    Authentication(#[from] AuthError),
    /// The credential lifecycle refused the stored state.
    #[error(transparent)]
    Credential(#[from] CredentialLifecycleError),
    /// The account id could not be resolved.
    #[error(transparent)]
    Account(#[from] AccountError),
    /// The account command codec refused the id or the capabilities.
    #[error(transparent)]
    AccountCommand(#[from] AccountCommandError),
    /// Capability discovery failed.
    #[error(transparent)]
    Discovery(#[from] DiscoveryError),
    /// A first bind was requested without explicit consent.
    #[error(
        "Explicit same-account pairing consent is required before sending the account command."
    )]
    BindNotConfirmed,
    /// A `fetch` session has no verified credential.
    #[error(
        "No verified credential for this account/watch. Run `pair --confirm-same-account-pair` first; fetch never binds or finishes a pending bind."
    )]
    CredentialRequired,
    /// A reconnect used a verified credential the watch no longer accepts.
    ///
    /// Two live causes: the watch was reset or re-paired, or Huawei Health on the phone reconnected
    /// and the watch dropped this Mac's token (`docs/fit4-connection-flow.md`, credential
    /// lifecycle). The stored record is left untouched; `pair` backs it up and starts a first bind.
    #[error(
        "The watch no longer accepts this computer's stored pairing (it was probably reset, or Huawei Health on your phone reconnected). Run `huabridge-fit pair --confirm-same-account-pair`; it backs up the old record and pairs again."
    )]
    StoredCredentialRejected {
        /// Stage that rejected the credential.
        stage: ConnectStage,
    },
    /// A reconnect has no stored credential.
    #[error("This Huawei authentication mode requires a stored credential.")]
    MissingSecretKey,
    /// A bind or reconnect had no matching watch id for the chosen credential intent.
    #[error("the chosen pairing intent cannot run over this authentication path")]
    IntentPathMismatch,
}

impl ConnectError {
    /// The stage the failure belongs to, for the final [`ProgressEvent::Failed`].
    #[must_use]
    pub const fn stage(&self) -> ConnectStage {
        match self {
            Self::Timeout { stage }
            | Self::Channel { stage, .. }
            | Self::Protocol { stage, .. }
            | Self::StoredCredentialRejected { stage } => *stage,
            Self::UnsupportedSupportType(_)
            | Self::MissingSupportType
            | Self::MissingSliceSize
            | Self::UnsupportedAuthenticationVersion(_)
            | Self::UnsupportedEncryptionMethod(_)
            | Self::Path(_) => ConnectStage::LinkParameters,
            Self::Security { stage, .. } => *stage,
            Self::Authentication(_) | Self::Credential(_) | Self::MissingSecretKey => {
                ConnectStage::Authenticating
            }
            Self::Discovery(_) => ConnectStage::Capabilities,
            Self::Account(_) | Self::AccountCommand(_) => ConnectStage::AccountSubmission,
            Self::Transport(_) | Self::IntentPathMismatch => ConnectStage::Authenticating,
            Self::BindNotConfirmed | Self::CredentialRequired => ConnectStage::Negotiation,
        }
    }

    /// True when the watch never accepted a usable link.
    ///
    /// The two cases this separates are "the Bluetooth link was not opened, or nobody answered on
    /// it" (true here) and "the watch answered and then something else failed" (false). The
    /// desktop sync stops opening further areas after the first true: every later area would wait
    /// for the same dead link. A rejected credential, a protocol error or a post-session failure is
    /// deliberately **not** unreachable: the watch answered, and the repair is different (pair
    /// again, or fix the area's read) rather than "the phone is holding the link".
    ///
    /// `Transport::Timeout` is what the macOS helper reports when RFCOMM could not be opened or
    /// answered in time (`helpers` `ErrorCode::Timeout`), the live failure this rule was written
    /// for (`docs/debugging.md`, "Unreachable watch / Huawei Health holding the link").
    #[must_use]
    pub const fn is_unreachable(&self) -> bool {
        match self {
            Self::Transport(
                TransportError::Timeout
                | TransportError::Closed
                | TransportError::Busy
                | TransportError::SdpFailed(_)
                | TransportError::Failed(_),
            ) => true,
            Self::Timeout { stage } => stage.is_before_session(),
            Self::Channel { stage, detail } => {
                stage.is_before_session()
                    && matches!(detail, ChannelError::Timeout | ChannelError::Closed)
            }
            _ => false,
        }
    }
}

/// A B2 authentication flow failed.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum AuthError {
    /// Classic HiChain rejected a step or a peer proof.
    #[error(transparent)]
    Classic(#[from] ClassicError),
    /// Legacy or HiChain Lite rejected a step.
    #[error(transparent)]
    Legacy(#[from] LegacyError),
    /// HiChain Lite rejected a step.
    #[error(transparent)]
    Lite(#[from] LiteError),
}

impl From<ClassicError> for ConnectError {
    fn from(error: ClassicError) -> Self {
        Self::Authentication(AuthError::Classic(error))
    }
}

impl From<LegacyError> for ConnectError {
    fn from(error: LegacyError) -> Self {
        Self::Authentication(AuthError::Legacy(error))
    }
}

impl From<LiteError> for ConnectError {
    fn from(error: LiteError) -> Self {
        Self::Authentication(AuthError::Lite(error))
    }
}

/// Options for [`connect_with`].
pub struct ConnectOptions<'a> {
    /// What the caller wants to do.
    pub intent: SessionIntent,
    /// Wall clock, used for the request-id sequence.
    pub clock: &'a dyn Clock,
    /// Per-watch credential scope; `None` reads the global records.
    pub device_address: Option<&'a str>,
    /// Per-request deadline.
    pub timeout: Duration,
    /// Deadline for the whole connection.
    pub overall_timeout: Duration,
    /// Ask `01/16` before negotiating (`WatchConnection.open` always does).
    pub device_status_required: bool,
    /// Phone model string the `01/33` request carries.
    pub phone_model: &'a str,
    /// Randomness for PIN/identity/salts/envelope IVs.
    pub random: Arc<dyn SecureRandom>,
    /// First HiChain request id; defaults to the clock in milliseconds.
    pub request_id_start: Option<u64>,
    /// Whether a legacy bind must run the `01/0f`/`01/0e` exchange.
    pub legacy_bond_policy: LegacyBondPolicy,
    /// Progress receiver.
    pub progress: Option<&'a mut dyn ProgressSink>,
    /// Minimum start-to-start spacing between commands; zero by default (simulator, tests).
    /// Live connections use [`LIVE_REQUEST_SPACING`].
    pub request_spacing: Duration,
    /// Experiment override for the post-auth configure step.
    ///
    /// `None` reads [`EXPERIMENT_CONFIGURE_ENV`] once. `Some(true)` is the approved experiment:
    /// right after authentication the connection sends Gadgetbridge's `01/07`, `01/05` and `01/08`
    /// before the intent's first command, and the channel is granted the matching policy rows
    /// (`docs/fit4-connection-flow.md`, "Post-auth configure experiment"). Never set it outside
    /// that experiment.
    pub experiment_configure: Option<bool>,
    /// Experiment override for the main-device declaration.
    ///
    /// `None` reads [`EXPERIMENT_MAIN_DEVICE_ENV`] once. `Some(true)` is the approved experiment:
    /// after capability discovery the connection sends Gadgetbridge's `01/3f` reverse capabilities
    /// and then `01/3e` set-up device status with relationship `1`, each only when the matching
    /// expanded bit was discovered, and the channel is granted the two policy rows
    /// (`docs/fit4-connection-flow.md`, "Main-device declaration (experiment, user-approved
    /// 2026-11-23)"). Independent of [`Self::experiment_configure`]; never set it outside that
    /// experiment.
    pub experiment_main_device: Option<bool>,
    /// Experiment override for the DataSync config reply.
    ///
    /// `None` reads [`EXPERIMENT_DATASYNC_REPLY_ENV`] once. Anything but [`DataSyncReply::Off`] is
    /// the approved experiment: a watch-initiated `37/01` config request is answered from the
    /// shared watch-request hook, as Gadgetbridge does for its feature-manager package
    /// ([`DataSyncReply::Gadgetbridge`]) or with the generic success acknowledgement for every
    /// package ([`DataSyncReply::Ack`]). The channel gets the matching
    /// `Experiment::DATASYNC_REPLY` row (`docs/fit4-connection-flow.md`, "DataSync config reply
    /// experiment"). Never set it outside that experiment.
    pub experiment_datasync_reply: Option<DataSyncReply>,
    /// Per-connection account submission (`1a/05`), on by default.
    ///
    /// `None` reads [`SUBMIT_ACCOUNT_ENV`] once: any value other than `0` keeps it on. After
    /// capability discovery and before the intent's first command, a non-`pair` connection sends
    /// the same `1a/05` the `pair` flow sends, gated on the same capabilities and capped at
    /// [`GB_INIT_STEP_TIMEOUT`]; a timeout or error is logged and the connection continues.
    /// Gadgetbridge sends it on every connection, and its absence was the Fit 4's ~26 s
    /// connection cut (`docs/data/fit4-observed.md` quirk 8). `Some(false)` is the diagnostic
    /// path. `pair` submits the account itself, so this never adds a second copy.
    pub submit_account: Option<bool>,
    /// Experiment override for the rest of Gadgetbridge's init queue.
    ///
    /// `None` reads [`EXPERIMENT_GB_INIT_ENV`] once. `Some(true)` is the approved experiment: after
    /// capability discovery the connection runs Gadgetbridge's `initializeDynamicServices` queue in
    /// order — `01/3c`, `1a/05`, `01/31`, `01/30`, `01/3f`/`01/3e`, `01/12`, `01/3d`, `01/35`,
    /// `01/1d`, `02/05`, `02/02`, `27/01`, `2a/06`, `01/21`, `25/04`, `25/0d`, `03/02`, `09/15`,
    /// `17/15`, `08/03`, `08/04` — each gated exactly as Gadgetbridge gates it and capped at
    /// [`GB_INIT_STEP_TIMEOUT`]. Settings writes stay out. The channel gets
    /// `Experiment::GB_INIT` (`docs/fit4-connection-flow.md`, "Gadgetbridge init queue
    /// experiment"). Never set it outside that experiment.
    pub experiment_gb_init: Option<bool>,
    /// The watch's advertised name, for the `01/3e` tag `02`.
    ///
    /// Gadgetbridge sends `supportProvider.getDevice().getName()`
    /// (`service/devices/huawei/requests/SendSetUpDeviceStatusRequest.java:46`), which for a
    /// Bluetooth-Classic Huawei watch is the name macOS/the scan reported (`GBDevice` is built
    /// from the discovery candidate's name, `impl/GBDeviceCandidate.java` and
    /// `impl/GBDevice.java:242`), e.g. `HUAWEI WATCH FIT 4-E4E`. Callers pass the discovered
    /// `DeviceRef.name`; `None` falls back to the profile's display name.
    pub watch_name: Option<&'a str>,
}

/// Environment variable that turns on the approved post-auth configure experiment.
///
/// `HUAWEI_FIT_EXPERIMENT_CONFIGURE=1` sends Gadgetbridge's `01/07`, `01/05` and `01/08` right
/// after authentication (see [`ConnectOptions::experiment_configure`]). Read once per connection;
/// any other value, or no value, leaves it off. `01/05` is a **write** to the watch's clock and the
/// user approved it for this experiment only (2026-11-23).
pub const EXPERIMENT_CONFIGURE_ENV: &str = "HUAWEI_FIT_EXPERIMENT_CONFIGURE";

/// Environment variable that turns on the approved main-device declaration experiment.
///
/// `HUABRIDGE_EXPERIMENT_MAIN_DEVICE=1` sends Gadgetbridge's `01/3f` reverse capabilities and
/// `01/3e` set-up device status (relationship `1`, "main device") after capability discovery (see
/// [`ConnectOptions::experiment_main_device`]). Read once per connection; any other value, or no
/// value, leaves it off. The user approved both commands on 2026-11-23, overriding this build's
/// read-only policy for exactly those two commands and their replies.
pub const EXPERIMENT_MAIN_DEVICE_ENV: &str = "HUABRIDGE_EXPERIMENT_MAIN_DEVICE";

/// Pre-rename main-device switch, still accepted with one deprecation line.
pub const EXPERIMENT_MAIN_DEVICE_ENV_LEGACY: &str = "HUAWEI_FIT_EXPERIMENT_MAIN_DEVICE";

/// Environment variable that turns on the approved DataSync config reply experiment.
///
/// `HUABRIDGE_EXPERIMENT_DATASYNC_REPLY=1` answers a watch `37/01` the way Gadgetbridge does — only
/// a `featureManager` action-2 request gets its feature answer. `=ack` additionally answers every
/// other package with the generic success acknowledgement, which is the mode the live run needs
/// because the Fit 4's 214-byte request does not come from `featureManager`
/// (`docs/data/fit4-observed.md` quirk 13). Read once per connection; any other value, or no value,
/// leaves the reply off. The user approved the reply on 2026-11-23, overriding the read-only policy
/// for exactly this command (`docs/fit4-connection-flow.md`, "DataSync config reply experiment").
pub const EXPERIMENT_DATASYNC_REPLY_ENV: &str = "HUABRIDGE_EXPERIMENT_DATASYNC_REPLY";

/// Pre-rename DataSync reply switch, still accepted with one deprecation line.
pub const EXPERIMENT_DATASYNC_REPLY_ENV_LEGACY: &str = "HUAWEI_FIT_EXPERIMENT_DATASYNC_REPLY";

/// Environment variable that turns the per-connection account submission off.
///
/// Every authenticated connection sends the `1a/05` account command after capability discovery,
/// exactly as Gadgetbridge's `SendExtendedAccountRequest` does (see
/// [`ConnectOptions::submit_account`]). Its absence was the Fit 4's ~26 s connection cut
/// (`docs/data/fit4-observed.md` quirk 8; live run 2026-11-23: the 880,266-byte file uploaded in
/// one 48.2 s connection with it). `HUAWEI_FIT_SUBMIT_ACCOUNT=0` turns the step off for
/// diagnostics; any other value, or no value, keeps it on. Read once per connection. The account id
/// goes to the watch only and is never logged.
pub const SUBMIT_ACCOUNT_ENV: &str = "HUAWEI_FIT_SUBMIT_ACCOUNT";

/// Environment variable that turns on the approved Gadgetbridge init queue.
///
/// `HUABRIDGE_EXPERIMENT_GB_INIT=1` runs the rest of Gadgetbridge's `initializeDynamicServices`
/// queue, in order and with its gates (see [`ConnectOptions::experiment_gb_init`]). Read once per
/// connection; any other value, or no value, leaves it off. Settings writes are never part of it.
pub const EXPERIMENT_GB_INIT_ENV: &str = "HUABRIDGE_EXPERIMENT_GB_INIT";

/// Pre-rename Gadgetbridge-init switch, still accepted with one deprecation line.
pub const EXPERIMENT_GB_INIT_ENV_LEGACY: &str = "HUAWEI_FIT_EXPERIMENT_GB_INIT";

/// The command `HuaweiState.supportsSmartAlarm` gates the `08/04` read on.
///
/// Not the request's own command id (`SMART_ALARM`, `0x04`): Gadgetbridge checks `0x08/0x02`
/// (`HuaweiState.java:405-406`) before `GetSmartAlarmList` sends `08/04`.
pub const SMART_ALARM_GATE: u8 = 0x02;

/// Longest wait for one init-queue or account step.
///
/// Gadgetbridge chains its requests with `setupTimeoutUntilNext(initTimeout)` and moves on when
/// the reply does not come; `initTimeout` is 2000 ms (`HuaweiSupportProvider.java:256`). The
/// experiments keep exactly that budget and never close the link on a step timeout, so a step the
/// watch ignores costs two seconds instead of the whole connection.
pub const GB_INIT_STEP_TIMEOUT: Duration = Duration::from_secs(2);

/// Command spacing for a real watch: none.
///
/// Live test 2026-11-22 on the Fit 4: the watch refuses commands (`0x000186A4`) about 28–30 s
/// after a connection starts, whatever the request rate (spacing 400 ms only lowered the number
/// of commands that fit). The knob stays for experiments; the fix for long areas is to reconnect
/// and resume, not to slow down.
pub const LIVE_REQUEST_SPACING: Duration = Duration::ZERO;

/// Time to let macOS tear down a failed RFCOMM channel before `pair` opens a new one.
///
/// Same 1.5 s the fetcher waits between area connections against the real Fit 4. The failed
/// channel is closed explicitly first; the pause covers the helper/IOBluetooth teardown that
/// happens after that.
pub const PAIR_RECOVERY_PAUSE: Duration = Duration::from_millis(1500);

impl<'a> ConnectOptions<'a> {
    /// The Swift CLI's defaults: 10 s requests, a 90 s overall budget, no device scope, OS
    /// randomness and no progress sink.
    #[must_use]
    pub fn new(intent: SessionIntent, clock: &'a dyn Clock) -> Self {
        Self {
            intent,
            clock,
            device_address: None,
            timeout: DEFAULT_TIMEOUT,
            overall_timeout: DEFAULT_OVERALL_TIMEOUT,
            device_status_required: true,
            phone_model: "Mac",
            random: Arc::new(OsRandom),
            request_id_start: None,
            legacy_bond_policy: LegacyBondPolicy::NotRequired,
            progress: None,
            request_spacing: Duration::ZERO,
            experiment_configure: None,
            experiment_main_device: None,
            experiment_datasync_reply: None,
            submit_account: None,
            experiment_gb_init: None,
            watch_name: None,
        }
    }

    /// Turns the approved post-auth configure experiment on or off (see
    /// [`Self::experiment_configure`] and [`EXPERIMENT_CONFIGURE_ENV`]).
    #[must_use]
    pub fn with_experiment_configure(mut self, configure: bool) -> Self {
        self.experiment_configure = Some(configure);
        self
    }

    /// Turns the approved main-device declaration experiment on or off (see
    /// [`Self::experiment_main_device`] and [`EXPERIMENT_MAIN_DEVICE_ENV`]).
    #[must_use]
    pub fn with_experiment_main_device(mut self, main_device: bool) -> Self {
        self.experiment_main_device = Some(main_device);
        self
    }

    /// Selects the approved DataSync config reply (see [`Self::experiment_datasync_reply`] and
    /// [`EXPERIMENT_DATASYNC_REPLY_ENV`]).
    #[must_use]
    pub fn with_experiment_datasync_reply(mut self, reply: DataSyncReply) -> Self {
        self.experiment_datasync_reply = Some(reply);
        self
    }

    /// Sets the per-connection account submission (see [`Self::submit_account`] and
    /// [`SUBMIT_ACCOUNT_ENV`]). `false` is the diagnostic path that turns it off.
    #[must_use]
    pub fn with_submit_account(mut self, submit_account: bool) -> Self {
        self.submit_account = Some(submit_account);
        self
    }

    /// Turns the approved Gadgetbridge init queue on or off (see
    /// [`Self::experiment_gb_init`] and [`EXPERIMENT_GB_INIT_ENV`]).
    #[must_use]
    pub fn with_experiment_gb_init(mut self, gb_init: bool) -> Self {
        self.experiment_gb_init = Some(gb_init);
        self
    }

    /// Sets the watch name the `01/3e` declaration carries (see [`Self::watch_name`]).
    #[must_use]
    pub fn with_watch_name(mut self, watch_name: &'a str) -> Self {
        self.watch_name = Some(watch_name);
        self
    }

    /// Spaces consecutive commands at least `spacing` apart (see [`LIVE_REQUEST_SPACING`]).
    #[must_use]
    pub fn with_request_spacing(mut self, spacing: Duration) -> Self {
        self.request_spacing = spacing;
        self
    }

    /// Scopes the credentials to one watch address.
    #[must_use]
    pub fn with_device_address(mut self, device_address: &'a str) -> Self {
        self.device_address = Some(device_address);
        self
    }

    /// Overrides the per-request deadline.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Overrides the overall deadline.
    #[must_use]
    pub fn with_overall_timeout(mut self, overall_timeout: Duration) -> Self {
        self.overall_timeout = overall_timeout;
        self
    }

    /// Replaces the OS random source, for deterministic tests.
    #[must_use]
    pub fn with_random(mut self, random: Arc<dyn SecureRandom>) -> Self {
        self.random = random;
        self
    }

    /// Fixes the first HiChain request id.
    #[must_use]
    pub fn with_request_id_start(mut self, request_id_start: u64) -> Self {
        self.request_id_start = Some(request_id_start);
        self
    }

    /// Skips `01/16`, for a watch that does not answer it.
    #[must_use]
    pub fn without_device_status(mut self) -> Self {
        self.device_status_required = false;
        self
    }

    /// Receives progress events.
    #[must_use]
    pub fn with_progress(mut self, progress: &'a mut dyn ProgressSink) -> Self {
        self.progress = Some(progress);
        self
    }
}

/// Everything a run needs that is not the transport, the profile, the store or the account.
struct Run<'a> {
    intent: SessionIntent,
    device_address: Option<&'a str>,
    timeout: Duration,
    overall_timeout: Duration,
    device_status_required: bool,
    phone_model: &'a str,
    random: Arc<dyn SecureRandom>,
    request_id_start: u64,
    bond_policy: LegacyBondPolicy,
    request_spacing: Duration,
    clock: &'a dyn Clock,
    experiment_configure: bool,
    experiment_main_device: bool,
    experiment_datasync_reply: DataSyncReply,
    submit_account: bool,
    experiment_gb_init: bool,
    watch_name: Option<&'a str>,
}

/// The configure experiment switch: the option when a caller set it, else
/// [`EXPERIMENT_CONFIGURE_ENV`].
///
/// Only the literal value `1` enables the experiment; anything else keeps it off.
fn experiment_configure_enabled(option: Option<bool>) -> bool {
    option.unwrap_or_else(|| {
        std::env::var(EXPERIMENT_CONFIGURE_ENV).is_ok_and(|value| value.trim() == "1")
    })
}

/// The main-device experiment switch: the option when a caller set it, else
/// [`EXPERIMENT_MAIN_DEVICE_ENV`].
///
/// Only the literal value `1` enables the experiment; anything else keeps it off. Independent of
/// [`experiment_configure_enabled`]: either experiment may run alone.
fn experiment_main_device_enabled(option: Option<bool>) -> bool {
    option.unwrap_or_else(|| {
        huabridge_config::env::string(
            EXPERIMENT_MAIN_DEVICE_ENV,
            EXPERIMENT_MAIN_DEVICE_ENV_LEGACY,
        )
        .is_some_and(|value| value.trim() == "1")
    })
}

/// The DataSync reply switch: the option when a caller set it, else
/// [`EXPERIMENT_DATASYNC_REPLY_ENV`].
///
/// `1` is Gadgetbridge's behaviour, `ack` adds the generic acknowledgement, and every other value
/// keeps the reply off (`policy::DataSyncReply::from_env_value`). Independent of the other two
/// experiments.
fn effective_datasync_reply(option: Option<DataSyncReply>) -> DataSyncReply {
    option.unwrap_or_else(|| {
        huabridge_config::env::string(
            EXPERIMENT_DATASYNC_REPLY_ENV,
            EXPERIMENT_DATASYNC_REPLY_ENV_LEGACY,
        )
        .map_or(DataSyncReply::Off, |value| {
            DataSyncReply::from_env_value(&value)
        })
    })
}

/// The per-connection account switch: the option when a caller set it, else
/// [`SUBMIT_ACCOUNT_ENV`].
///
/// On unless the environment says the literal value `0`; the option, when present, wins.
/// Independent of every other switch.
fn submit_account_enabled(option: Option<bool>) -> bool {
    option.unwrap_or_else(|| {
        std::env::var(SUBMIT_ACCOUNT_ENV).map_or(true, |value| value.trim() != "0")
    })
}

/// The Gadgetbridge-init switch: the option when a caller set it, else [`EXPERIMENT_GB_INIT_ENV`].
///
/// Only the literal value `1` enables the experiment; anything else keeps it off. Independent of
/// every other switch.
fn experiment_gb_init_enabled(option: Option<bool>) -> bool {
    option.unwrap_or_else(|| {
        huabridge_config::env::string(EXPERIMENT_GB_INIT_ENV, EXPERIMENT_GB_INIT_ENV_LEGACY)
            .is_some_and(|value| value.trim() == "1")
    })
}

/// Connects, authenticates and discovers capabilities.
///
/// Port of `WatchConnection.open` with `allowBind` implied by the intent. Records are global
/// (`device_address == None`); use [`connect_device`] or [`connect_with`] for per-watch records.
///
/// # Errors
///
/// As [`connect_with`].
pub async fn connect<T: Transport + 'static>(
    transport: T,
    profile: &DeviceProfile,
    store: &dyn CredentialStore,
    account: &Account,
    intent: SessionIntent,
    clock: &dyn Clock,
) -> Result<AuthenticatedSession, ConnectError> {
    connect_with(
        transport,
        profile,
        store,
        account,
        ConnectOptions::new(intent, clock),
    )
    .await
}

/// Connects with the credentials scoped to one watch address.
///
/// # Errors
///
/// As [`connect_with`].
pub async fn connect_device<T: Transport + 'static>(
    transport: T,
    device_address: &str,
    profile: &DeviceProfile,
    store: &dyn CredentialStore,
    account: &Account,
    intent: SessionIntent,
    clock: &dyn Clock,
) -> Result<AuthenticatedSession, ConnectError> {
    connect_with(
        transport,
        profile,
        store,
        account,
        ConnectOptions::new(intent, clock).with_device_address(device_address),
    )
    .await
}

/// One boxed connect attempt over a freshly opened link.
pub type PairAttemptFuture<'p> =
    std::pin::Pin<Box<dyn Future<Output = Result<AuthenticatedSession, ConnectError>> + Send + 'p>>;

/// Boxes one attempt so [`pair_recovering`] can call it twice with different sink borrows.
pub fn boxed_pair_attempt<'p, F>(future: F) -> PairAttemptFuture<'p>
where
    F: Future<Output = Result<AuthenticatedSession, ConnectError>> + Send + 'p,
{
    Box::pin(future)
}

/// Runs one confirmed `pair` over a freshly opened link.
///
/// Implemented by the CLI and the desktop app so [`pair_recovering`] can call the same connect
/// sequence twice without owning their borrowed [`ConnectOptions`] fields.
pub trait PairConnect {
    /// Connects, authenticates and discovers capabilities over `transport`.
    ///
    /// The returned future borrows `self` and `progress` for the attempt only.
    fn connect<'a>(
        &'a mut self,
        transport: DynTransport,
        progress: &'a mut dyn ProgressSink,
    ) -> PairAttemptFuture<'a>;

    /// How long to wait after a rejected credential before opening the next link.
    ///
    /// The live callers return [`PAIR_RECOVERY_PAUSE`]; the simulator and tests keep zero.
    fn recovery_pause(&self) -> Duration {
        Duration::ZERO
    }
}

/// Pairs once, recovering from a watch that no longer accepts the stored credential.
///
/// The first attempt runs the normal confirmed `pair`. Only when it fails with one of the two
/// classic HiChain stale-pairing signatures ([`is_stale_pairing_rejection`]) **and** a verified
/// credential is still stored does this back up the store, retire the verified and pending records
/// for this watch, close the failed link (by dropping its transport) and open one fresh transport
/// for a first bind. A second failure is returned as-is; there is never a third attempt. The backup
/// stays either way.
///
/// The caller owns both link creation and option building, because `ConnectOptions` borrows the
/// progress sink for the lifetime of one attempt; boxing the attempt keeps those borrows out of
/// this signature. `open` is called at most twice. `attempt` must build a confirmed `pair` with
/// the given progress sink. `announce` receives the one user-facing recovery sentence before
/// anything is backed up or deleted. [`PairConnect::recovery_pause`] waits between the closed
/// failed link and the next open; the live implementations return [`PAIR_RECOVERY_PAUSE`], the
/// simulator and tests keep zero.
///
/// # Errors
///
/// The transport failure from `open`, the connect failure, or a backup failure. A backup failure
/// leaves every credential record in place.
pub async fn pair_recovering<F, Fut, A>(
    mut open: F,
    store: &dyn CredentialStore,
    account: &Account,
    device_address: Option<&str>,
    progress: &mut dyn ProgressSink,
    attempt: &mut A,
    announce: &mut (dyn FnMut(&str) + Send),
) -> Result<AuthenticatedSession, ConnectError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<DynTransport, TransportError>>,
    A: PairConnect,
{
    let first_error = match attempt.connect(open().await?, &mut *progress).await {
        Ok(session) => return Ok(session),
        Err(error) => error,
    };
    if !is_stale_pairing_rejection(&first_error) {
        return Err(first_error);
    }
    let lifecycle = CredentialLifecycle::new(store);
    if !matches!(
        lifecycle.verified_credential(account.id(), device_address),
        Ok(Some(_))
    ) {
        return Err(first_error);
    }

    announce(
        "The watch no longer accepts the stored pairing; backing up the old record and pairing \
         again. Accept the pairing confirmation on the watch; decline any reset/restore prompt.",
    );
    if let Err(error) = store.backup("stale") {
        return Err(ConnectError::Credential(error.into()));
    }
    lifecycle.retire_verified(device_address)?;

    // The connect error path closed the failed channel before returning; give macOS and the
    // helper time to finish tearing the RFCOMM link down before opening the next one.
    let pause = attempt.recovery_pause();
    if !pause.is_zero() {
        tokio::time::sleep(pause).await;
    }
    attempt.connect(open().await?, &mut *progress).await
}

/// True for the classic HiChain signatures a watch with a forgotten token produces.
///
/// Two signatures are known, both with a verified credential stored for this watch:
///
/// - [`ClassicError::PeerProofRejected`], a later op-2 step (the 2026-11-22 stale pairing);
/// - [`ClassicError::PeerRefused`] at step 1 (the 2026-11-23 stale pairing: after Huawei Health on
///   the phone reconnected, the Fit 4 refused the first op-2 step with `errorCode` `-1`).
///
/// The step-1 rule is narrow because a verified credential always selects `Reconnect`, i.e. op 2;
/// an op-1 first bind has no verified credential and is excluded by the credential check the
/// callers apply before treating a rejection as stale.
fn is_stale_pairing_rejection(error: &ConnectError) -> bool {
    matches!(
        error,
        ConnectError::Authentication(AuthError::Classic(ClassicError::PeerProofRejected))
            | ConnectError::Authentication(AuthError::Classic(ClassicError::PeerRefused {
                step: 1,
                ..
            }))
    )
}

/// Connects with full options: deadlines, randomness, request ids and progress.
///
/// # Errors
///
/// [`ConnectError`] for a policy refusal, a link/frame/timeout failure, a credential rule, an
/// authentication failure, a capability failure or an account command failure. Every failure
/// happens before the next command would be written.
pub async fn connect_with<T: Transport + 'static>(
    transport: T,
    profile: &DeviceProfile,
    store: &dyn CredentialStore,
    account: &Account,
    options: ConnectOptions<'_>,
) -> Result<AuthenticatedSession, ConnectError> {
    let ConnectOptions {
        intent,
        clock,
        device_address,
        timeout,
        overall_timeout,
        device_status_required,
        phone_model,
        random,
        request_id_start,
        legacy_bond_policy,
        mut progress,
        request_spacing,
        experiment_configure,
        experiment_main_device,
        experiment_datasync_reply,
        submit_account,
        experiment_gb_init,
        watch_name,
    } = options;
    let request_id_start = request_id_start
        .unwrap_or_else(|| u64::try_from(clock.now().timestamp_millis()).unwrap_or(0));
    let run = Run {
        intent,
        device_address,
        timeout,
        overall_timeout,
        device_status_required,
        phone_model,
        random,
        request_id_start,
        bond_policy: legacy_bond_policy,
        request_spacing,
        clock,
        experiment_configure: experiment_configure_enabled(experiment_configure),
        experiment_main_device: experiment_main_device_enabled(experiment_main_device),
        experiment_datasync_reply: effective_datasync_reply(experiment_datasync_reply),
        submit_account: submit_account_enabled(submit_account),
        experiment_gb_init: experiment_gb_init_enabled(experiment_gb_init),
        watch_name,
    };
    let result = connect_inner(transport, profile, store, account, run, &mut progress)
        .await
        .map_err(|error| {
            stored_credential_rejection(intent, store, account, device_address, error)
        });
    if let Err(error) = &result {
        emit(
            &mut progress,
            ProgressEvent::Failed {
                stage: error.stage(),
                reason: error.to_string(),
            },
        );
    }
    result
}

/// Maps a verified credential the watch rejected to [`ConnectError::StoredCredentialRejected`].
///
/// All three conditions must hold: the run did not ask for `pair`, a verified (persistent)
/// credential is still stored for this watch, and the failure is one of the classic HiChain
/// stale-pairing signatures ([`is_stale_pairing_rejection`]). Timeouts, transport errors, other
/// auth errors and a pending-only credential keep their own variant.
fn stored_credential_rejection(
    intent: SessionIntent,
    store: &dyn CredentialStore,
    account: &Account,
    device_address: Option<&str>,
    error: ConnectError,
) -> ConnectError {
    if matches!(intent, SessionIntent::Pair(_)) {
        return error;
    }
    if !is_stale_pairing_rejection(&error) {
        return error;
    }
    let lifecycle = CredentialLifecycle::new(store);
    match lifecycle.verified_credential(account.id(), device_address) {
        Ok(Some(_)) => ConnectError::StoredCredentialRejected {
            stage: error.stage(),
        },
        _ => error,
    }
}

async fn connect_inner<T: Transport + 'static>(
    transport: T,
    profile: &DeviceProfile,
    store: &dyn CredentialStore,
    account: &Account,
    run: Run<'_>,
    progress: &mut Option<&mut dyn ProgressSink>,
) -> Result<AuthenticatedSession, ConnectError> {
    let deadline = Instant::now() + run.overall_timeout;
    let lifecycle = CredentialLifecycle::new(store);
    let identity = lifecycle.ensure_client_identity(run.device_address, run.random.as_ref())?;

    let mut channel = Channel::new(transport, run.timeout, run.intent.policy_intent());
    channel.set_ignores_unhandled_pushes(run.intent.is_read_only());
    // A delete-music session sends several `25/08` operations one after another on one
    // connection, and a watchface manage session reads `27/02`/`27/06` before and after its one
    // `27/03`; each request is awaited before the next is written, so repeating the
    // service/command cannot leave two replies in flight.
    channel.set_allows_repeated_requests(matches!(
        run.intent,
        SessionIntent::MusicManage | SessionIntent::WatchfaceManage
    ));
    channel.set_min_request_interval(run.request_spacing);
    // The experiments are independent and may run together; the channel holds the flag set so
    // each keeps its own rows (`huabridge_proto::policy::EXPERIMENT_CONFIGURE`,
    // `EXPERIMENT_MAIN_DEVICE` and `EXPERIMENT_DATASYNC_REPLY`).
    let experiments = policy::Experiment::OFF
        .with(if run.experiment_configure {
            policy::Experiment::CONFIGURE
        } else {
            policy::Experiment::OFF
        })
        .with(if run.experiment_main_device {
            policy::Experiment::MAIN_DEVICE
        } else {
            policy::Experiment::OFF
        })
        .with(if run.experiment_datasync_reply.is_off() {
            policy::Experiment::OFF
        } else {
            policy::Experiment::DATASYNC_REPLY
        })
        .with(if run.experiment_gb_init {
            policy::Experiment::GB_INIT
        } else {
            policy::Experiment::OFF
        });
    if !experiments.is_off() {
        channel.set_experiment(experiments);
    }
    channel.set_datasync_reply(run.experiment_datasync_reply);

    // 1. Link parameters.
    emit(
        progress,
        ProgressEvent::Started(ConnectStage::LinkParameters),
    );
    // `codec::link::request()` returns a complete frame; the channel frames messages itself, so
    // this is the same four empty tags it wraps.
    let link_request = Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]);
    let reply = channel
        .request(
            Request::new(link_codec::SERVICE, link_codec::COMMAND, &link_request)
                .with_deadline(deadline),
        )
        .await
        .map_err(|error| stage_channel(ConnectStage::LinkParameters, error))?;
    let parameters =
        link_codec::parse_typed(&reply.payload).map_err(|source| ConnectError::Protocol {
            stage: ConnectStage::LinkParameters,
            detail: source,
        })?;
    let support_type = check_link_parameters(&parameters)?;
    let slice_size = parameters
        .slice_size
        .ok_or(ConnectError::MissingSliceSize)?;
    channel
        .set_slice_size(slice_size)
        .map_err(|error| stage_channel(ConnectStage::LinkParameters, error))?;
    tracing::debug!(
        stage = ConnectStage::LinkParameters.as_str(),
        slice_size = channel.slice_size(),
        support_type,
        "connect stage"
    );
    emit(
        progress,
        ProgressEvent::Finished(ConnectStage::LinkParameters),
    );

    // 2. Device status.
    emit(progress, ProgressEvent::Started(ConnectStage::DeviceStatus));
    let device_status = if run.device_status_required {
        let payload = security::device_status_request_payload();
        let reply = channel
            .request(
                Request::new(security::SERVICE, security::DEVICE_STATUS_COMMAND, &payload)
                    .with_deadline(deadline),
            )
            .await
            .map_err(|error| stage_channel(ConnectStage::DeviceStatus, error))?;
        security::parse_device_status(&reply.payload)
            .map_err(|error| stage_security(ConnectStage::DeviceStatus, error))?
            .value()
    } else {
        None
    };
    emit(
        progress,
        ProgressEvent::Finished(ConnectStage::DeviceStatus),
    );

    // 3. Security negotiation.
    emit(progress, ProgressEvent::Started(ConnectStage::Negotiation));
    let (path, authentication_mode) = if support_type == 0x00 {
        (AuthPath::Legacy, 0x00)
    } else {
        let mode = if support_type == 0x04 { 0x04 } else { 0x02 };
        let payload = security::negotiation_request_payload(
            mode,
            &identity.security_negotiation_uuid(),
            run.phone_model,
            Some(parameters.encryption_method),
        );
        let reply = channel
            .request(
                Request::new(security::SERVICE, security::NEGOTIATION_COMMAND, &payload)
                    .with_deadline(deadline),
            )
            .await
            .map_err(|error| stage_channel(ConnectStage::Negotiation, error))?;
        let negotiation = security::parse_negotiation_response(&reply.payload)
            .map_err(|error| stage_security(ConnectStage::Negotiation, error))?;
        (
            select(support_type, Some(negotiation.negotiated_auth_type))?,
            mode,
        )
    };
    emit(progress, ProgressEvent::Finished(ConnectStage::Negotiation));

    // 4. Intent choice and the credential rules, all before any authentication byte.
    let selected_mode = AuthenticationMode {
        path,
        support_type,
        authentication_mode,
    };
    let pairing_intent = choose_intent(&lifecycle, account, run.device_address, run.intent)?;
    check_credential_state(
        &lifecycle,
        account,
        run.device_address,
        pairing_intent,
        path,
        selected_mode,
    )?;
    tracing::debug!(
        auth_path = path.as_str(),
        pairing_intent = pairing_intent.as_str(),
        "connect authentication"
    );

    // 5. Authentication.
    emit(
        progress,
        ProgressEvent::Started(ConnectStage::Authenticating),
    );
    let context = AuthContext {
        channel: &mut channel,
        parameters: &parameters,
        identity: &identity,
        intent: pairing_intent,
        selected_mode,
        account_id: account.id(),
        device_address: run.device_address,
        lifecycle: &lifecycle,
        random: run.random.as_ref(),
        request_id_start: run.request_id_start,
        deadline,
        bond_policy: run.bond_policy,
    };
    let authenticated = match authenticate(context, path).await {
        Ok(authenticated) => authenticated,
        Err(error) => {
            // A rejected credential leaves a live but unusable HiChain session. Close the channel
            // explicitly before returning, so a recovery can reopen RFCOMM safely; the error is
            // returned unchanged.
            channel.close().await;
            return Err(error);
        }
    };
    emit(
        progress,
        ProgressEvent::Finished(ConnectStage::Authenticating),
    );

    // 6. Encrypted capability discovery.
    emit(progress, ProgressEvent::Started(ConnectStage::Capabilities));
    let mut channel = EncryptedChannel::new(
        channel,
        authenticated.session_key.as_bytes().to_vec(),
        parameters.encryption_method,
        support_type,
        authenticated.encryption_counter,
        run.random.clone(),
        run.timeout.max(Duration::from_secs(10)),
    )
    .map_err(|error| stage_channel(ConnectStage::Capabilities, error))?;
    // Gadgetbridge's per-model coordinator, not LinkParams, decides whether post-auth payloads are
    // sealed (`HuaweiCoordinator.isTransactionCrypted`); the Fit 4 keeps the envelope, several Honor and
    // older models send plaintext TLVs.
    channel.set_transactions_encrypted(profile.transactions_encrypted);
    if run.experiment_configure {
        run_configure_experiment(&mut channel, run.clock, deadline).await;
    }
    let capabilities = capabilities::discover_all(&mut channel, profile).await?;
    emit(
        progress,
        ProgressEvent::Finished(ConnectStage::Capabilities),
    );

    // Gadgetbridge's main-device declaration comes after capability discovery and before the
    // intent's first command. Approved experiment only; either reply failing leaves the session
    // usable.
    //
    // The account submission goes first: Gadgetbridge queues `1a/05` before the declaration
    // (`HuaweiSupportProvider.java:1056-1060`), and the account command is what makes the watch
    // keep the connection alive (`docs/data/fit4-observed.md` quirk 8).
    let is_pair = matches!(run.intent, SessionIntent::Pair(_));
    let mut account_report = None;
    if run.submit_account && !is_pair {
        account_report = send_account_step(&mut channel, account, &capabilities, deadline).await;
    }
    let account_sent = account_report.is_some();
    let watch_name = run.watch_name.unwrap_or(&profile.display_name);
    let declaration_sent = if run.experiment_main_device {
        run_main_device_experiment(&mut channel, &capabilities, watch_name, deadline).await;
        true
    } else {
        false
    };
    if run.experiment_gb_init {
        let init = GbInitContext {
            capabilities: &capabilities,
            account,
            watch_name,
            protocol_version: parameters.protocol_version,
            timestamp_millis: run.clock.now().timestamp_millis(),
            account_sent,
            declaration_sent,
            pair_intent: is_pair,
        };
        run_gb_init_experiment(&mut channel, &init, deadline).await;
    }

    // 7. Account submission: `pair`'s own, after the init chain and never twice.
    let account_report = if is_pair {
        emit(
            progress,
            ProgressEvent::Started(ConnectStage::AccountSubmission),
        );
        let report = submit_account(&mut channel, account, &capabilities).await?;
        emit(
            progress,
            ProgressEvent::Finished(ConnectStage::AccountSubmission),
        );
        Some(report)
    } else {
        account_report
    };

    Ok(AuthenticatedSession {
        profile: profile.clone(),
        pairing_intent,
        request_intent: run.intent,
        authentication_path: path,
        support_type,
        authentication_mode,
        authentication_version: parameters.authentication_version,
        encryption_method: parameters.encryption_method,
        device_status,
        capabilities,
        channel,
        account_report,
    })
}

/// How long the `01/3f` reverse-capabilities request may wait for its reply.
///
/// Only `01/3f` is a request. The Fit 4 answered it within the live run
/// (2026-11-23), but a watch that ignores it must not eat the whole connection budget (the Fit 4's
/// own limit is about 26 s). Five seconds covers a live reply with margin and leaves the upload its
/// bytes.
pub const MAIN_DEVICE_STEP_TIMEOUT: Duration = Duration::from_secs(5);

/// Runs Gadgetbridge's main-device declaration once, for the approved experiment.
///
/// Port of the two requests `initializeDynamicServices` queues after capability discovery
/// (`service/devices/huawei/HuaweiSupportProvider.java:1059-1060`):
/// `SendReverseCapabilitiesRequest` (`01/3f`, only when expanded bit 182 is set,
/// `HuaweiState.supportsReverseCapabilities`) and then `SendSetUpDeviceStatusRequest` (`01/3e`,
/// only when bit 109 is set, `HuaweiState.supportsMultiDevice`), with relationship `1`
/// ("mainDevice") and the watch's name (`SendSetUpDeviceStatusRequest.java:45-46`). The user
/// approved both commands on 2026-11-23 (`docs/fit4-connection-flow.md`, "Main-device
/// declaration (experiment, user-approved 2026-11-23)").
///
/// Each step is gated by its own discovered bit, so a watch that advertises only one gets only
/// that one. `01/3f` is a request and its reply is logged; `01/3e` is **fire-and-forget**:
/// Gadgetbridge's init chain simply moves on after its 2 s `initTimeout` when no reply comes
/// (`HuaweiSupportProvider.java:256`, `:838`), and the 2026-11-23 live run showed the watch never
/// answers it directly — it starts sending phone-info requests instead. Waiting for a reply there
/// made the channel close the link on its own timeout. Nothing on the wire is logged beyond the
/// step name, whether it was answered and the `7f` code.
async fn run_main_device_experiment(
    channel: &mut EncryptedChannel,
    capabilities: &SessionCapabilities,
    watch_name: &str,
    deadline: Instant,
) {
    // A silent watch must not consume the connection budget the intent needs.
    let deadline = deadline.min(Instant::now() + MAIN_DEVICE_STEP_TIMEOUT);
    if capabilities
        .capabilities
        .has_bit(ExpandedCapability::REVERSE_CAPABILITIES)
    {
        let payload = device_codec::reverse_capabilities_payload();
        main_device_step(
            channel,
            "01/3f",
            device_codec::REVERSE_CAPABILITIES_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        tracing::debug!(
            step = %"01/3f",
            skipped = %"expanded bit 182 is not set",
            "main-device"
        );
    }

    if capabilities
        .capabilities
        .has_bit(ExpandedCapability::MULTI_DEVICE)
    {
        // Fire-and-forget: the watch answers by acting as if this host were its phone, not with a
        // `01/3e` reply. A late reply, if any, is skipped like a push. Sending cannot time out, so
        // nothing here can close the channel.
        match send_set_up_device_status(channel, watch_name).await {
            Ok(()) => tracing::debug!("main-device step=01/3e sent (no reply expected)"),
            Err(error) => {
                tracing::debug!(step = %"01/3e", ok = false, %error, "main-device");
            }
        }
    } else {
        tracing::debug!(
            step = %"01/3e",
            skipped = %"expanded bit 109 is not set",
            "main-device"
        );
    }
}

/// Sends the `01/3e` main-device declaration without waiting for a reply.
///
/// Port of `DeviceConfig.SetUpDeviceStatusRequest` as `SendSetUpDeviceStatusRequest` builds it
/// (`devices/huawei/packets/DeviceConfig.java:2150-2164`,
/// `service/devices/huawei/requests/SendSetUpDeviceStatusRequest.java:45-46`): relationship `1`
/// ("mainDevice"), the watch's name, and a single `00`. Both approved experiments that queue it
/// (the main-device declaration and the Gadgetbridge init chain) call this one function, so the
/// wire bytes cannot drift between them.
async fn send_set_up_device_status(
    channel: &mut EncryptedChannel,
    watch_name: &str,
) -> Result<(), ChannelError> {
    let payload = device_codec::set_up_device_status_payload(
        device_codec::MAIN_DEVICE_RELATIONSHIP,
        watch_name,
    );
    channel
        .send(
            device_codec::SERVICE,
            device_codec::SET_UP_DEVICE_STATUS_COMMAND,
            &payload,
            true,
        )
        .await
}

/// Sends the `01/3f` request and logs only the step name and whether it was answered.
///
/// Same rule as [`configure_step`]: a watch error is a protocol status (`7f`), not key material,
/// so it is logged by code, and a failed request never stops the connection. The event text is
/// `main-device` plus the `step`/`ok`/`code` fields, so a trace line reads
/// `main-device step=01/3f ok=true`.
async fn main_device_step(
    channel: &mut EncryptedChannel,
    step: &'static str,
    command: u8,
    payload: &[u8],
    deadline: Instant,
) {
    let request =
        EncryptedRequest::new(device_codec::SERVICE, command, payload).with_deadline(deadline);
    match channel.request(request).await {
        Ok(reply) => {
            let code = status_code(&reply.payload);
            tracing::debug!(step = %step, ok = code.is_none(), code = ?code, "main-device");
        }
        Err(error) => {
            tracing::debug!(step = %step, ok = false, %error, "main-device");
        }
    }
}

/// Sends Gadgetbridge's `1a/05` account command on a non-pair connection.
///
/// Port of `SendExtendedAccountRequest` as Gadgetbridge queues it on every connection
/// (`service/devices/huawei/HuaweiSupportProvider.java:1056`,
/// `service/devices/huawei/requests/SendExtendedAccountRequest.java`): the same payload the
/// `pair` flow sends ([`account::request_payload`], gated on the watch advertising `1a/05` and
/// `1a/06`), with Gadgetbridge's 2 s `initTimeout` as the cap. A timeout or any other failure is
/// logged and the connection continues; the reply itself was never captured, so it is only
/// reported as received or missing. Nothing here logs the id.
///
/// Returns `None` when the watch does not advertise both account commands (nothing was sent) and
/// the report otherwise, which is what [`AuthenticatedSession::account_report`] carries.
async fn send_account_step(
    channel: &mut EncryptedChannel,
    account: &Account,
    capabilities: &SessionCapabilities,
    deadline: Instant,
) -> Option<AccountSubmissionReport> {
    let payload = match account::request_payload(account.id(), &capabilities.capabilities) {
        Ok(payload) => payload,
        Err(error) => {
            tracing::debug!(step = %"1a/05", ok = false, %error, "gb-init");
            return None;
        }
    };
    let request = EncryptedRequest::new(account::SERVICE, account::COMMAND, &payload)
        .ignore_unsolicited()
        .with_deadline(deadline)
        .with_timeout(GB_INIT_STEP_TIMEOUT);
    match channel.try_request(request).await {
        Ok(reply) => {
            let code = status_code(&reply.payload);
            tracing::debug!(step = %"1a/05", ok = code.is_none(), code = ?code, "gb-init");
            Some(AccountSubmissionReport {
                response: AccountResponse::ReceivedButUnclassified,
            })
        }
        Err(error) => {
            tracing::debug!(step = %"1a/05", ok = false, %error, "gb-init");
            matches!(error, ChannelError::Timeout).then_some(AccountSubmissionReport {
                response: AccountResponse::SentNoReplyBeforeTimeout,
            })
        }
    }
}

/// Everything Gadgetbridge's init queue gates on, plus what this connection already sent.
struct GbInitContext<'a> {
    /// The watch's advertised services, commands and expanded bits.
    capabilities: &'a SessionCapabilities,
    /// The account the `1a/05` step submits, when no other step already did.
    account: &'a Account,
    /// The watch name `01/3e` carries.
    watch_name: &'a str,
    /// Protocol version from `01/01`; Gadgetbridge's notification gates need version 2.
    protocol_version: Option<u8>,
    /// The run clock, for the `01/30` timestamp Gadgetbridge writes as milliseconds.
    timestamp_millis: i64,
    /// True when this connection already sent `1a/05` before the init chain.
    account_sent: bool,
    /// True when the main-device experiment already sent `01/3f` and `01/3e`.
    declaration_sent: bool,
    /// True for `pair`, which submits the account itself after this chain.
    pair_intent: bool,
}

impl GbInitContext<'_> {
    /// Port of `HuaweiState.supportsCommandForService`.
    fn command(&self, service: u8, command: u8) -> bool {
        self.capabilities
            .capabilities
            .supports_command(service, command)
    }

    /// Port of `HuaweiState.supportsExpandCapability`.
    fn bit(&self, bit: u16) -> bool {
        self.capabilities.capabilities.has_bit(bit)
    }

    /// Gadgetbridge's `getProtocolVersion() == 2`.
    fn protocol_version_two(&self) -> bool {
        self.protocol_version == Some(2)
    }
}

/// Runs Gadgetbridge's dynamic init queue once, for the approved experiment.
///
/// Port of `HuaweiSupportProvider.initializeDynamicServices`
/// (`service/devices/huawei/HuaweiSupportProvider.java:1055-1102`), in the queue's order and with
/// each step's own gate (`HuaweiState`). Only the reads and the session/handshake steps are here;
/// every settings write in the same queue stays unsent
/// (`docs/fit4-connection-flow.md`, "Gadgetbridge init queue experiment" lists them).
///
/// Every step waits at most [`GB_INIT_STEP_TIMEOUT`], like Gadgetbridge's `initTimeout`, and a
/// timeout never closes the channel: the chain moves on to the next step. `01/3e` is
/// fire-and-forget, exactly as in the main-device experiment, because the watch never answers it.
async fn run_gb_init_experiment(
    channel: &mut EncryptedChannel,
    context: &GbInitContext<'_>,
    deadline: Instant,
) {
    // 01/3C GetDualChannel: BR only (this host is BR only) and expanded bit 56.
    if context.bit(ExpandedCapability::DUAL_SOCKET) {
        let payload = device_codec::dual_channel_request_payload(
            context.bit(ExpandedCapability::EXTEND_SOCKET),
        );
        gb_init_request(
            channel,
            "01/3c",
            device_codec::SERVICE,
            device_codec::DUAL_CHANNEL_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("01/3c", "expanded bit 56 is not set");
    }

    // 1A/05 SendExtendedAccountRequest.
    if context.pair_intent {
        gb_init_skip("1a/05", "pair submits the account after this chain");
    } else if context.account_sent {
        gb_init_skip(
            "1a/05",
            "the account submission before this chain already sent it",
        );
    } else if !context
        .capabilities
        .capabilities
        .supports_same_account_pairing()
    {
        gb_init_skip("1a/05", "1a/05 and 1a/06 are not both advertised");
    } else {
        let _ = send_account_step(channel, context.account, context.capabilities, deadline).await;
    }

    // 01/31 GetSettingRelated.
    if context.command(device_codec::SERVICE, device_codec::SETTING_RELATED_COMMAND) {
        let payload = device_codec::setting_related_request_payload();
        gb_init_request(
            channel,
            "01/31",
            device_codec::SERVICE,
            device_codec::SETTING_RELATED_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("01/31", "01/31 is not advertised");
    }

    // 01/30 AcceptAgreements: the one write in this chain, and the reason it needs approval.
    if context.command(
        device_codec::SERVICE,
        device_codec::ACCEPT_AGREEMENT_COMMAND,
    ) {
        let payload = device_codec::accept_agreement_request_payload(context.timestamp_millis);
        gb_init_request(
            channel,
            "01/30",
            device_codec::SERVICE,
            device_codec::ACCEPT_AGREEMENT_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("01/30", "01/30 is not advertised");
    }

    // 01/3F and 01/3E, the main-device declaration (shared code with the other experiment).
    if context.declaration_sent {
        gb_init_skip("01/3f", "the main-device experiment already sent it");
        gb_init_skip("01/3e", "the main-device experiment already sent it");
    } else {
        if context.bit(ExpandedCapability::REVERSE_CAPABILITIES) {
            let payload = device_codec::reverse_capabilities_payload();
            gb_init_request(
                channel,
                "01/3f",
                device_codec::SERVICE,
                device_codec::REVERSE_CAPABILITIES_COMMAND,
                &payload,
                deadline,
            )
            .await;
        } else {
            gb_init_skip("01/3f", "expanded bit 182 is not set");
        }
        if context.bit(ExpandedCapability::MULTI_DEVICE) {
            // Fire-and-forget, like the main-device experiment: the watch reacts by asking for
            // phone information instead of answering `01/3e`.
            match send_set_up_device_status(channel, context.watch_name).await {
                Ok(()) => tracing::debug!("gb-init step=01/3e sent (no reply expected)"),
                Err(error) => {
                    tracing::debug!(step = %"01/3e", ok = false, %error, "gb-init");
                }
            }
        } else {
            gb_init_skip("01/3e", "expanded bit 109 is not set");
        }
    }

    // 01/12 GetActivityType.
    if context.command(device_codec::SERVICE, device_codec::ACTIVITY_TYPE_COMMAND) {
        let payload = device_codec::activity_type_request_payload();
        gb_init_request(
            channel,
            "01/12",
            device_codec::SERVICE,
            device_codec::ACTIVITY_TYPE_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("01/12", "01/12 is not advertised");
    }

    // 01/3D GetWearStatus.
    if context.bit(ExpandedCapability::MULTI_DEVICE) {
        let payload = device_codec::wear_status_request_payload();
        gb_init_request(
            channel,
            "01/3d",
            device_codec::SERVICE,
            device_codec::WEAR_STATUS_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("01/3d", "expanded bit 109 is not set");
    }

    // 01/35 GetConnectStatus (`connected = 1`).
    if context.command(device_codec::SERVICE, device_codec::CONNECT_STATUS_COMMAND) {
        let payload = device_codec::connect_status_request_payload();
        gb_init_request(
            channel,
            "01/35",
            device_codec::SERVICE,
            device_codec::CONNECT_STATUS_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("01/35", "01/35 is not advertised");
    }

    // 01/1D GetDndLiftWristType: a read of the watch's DND/lift type.
    if context.command(
        device_codec::SERVICE,
        device_codec::DND_LIFT_WRIST_TYPE_COMMAND,
    ) {
        let payload = device_codec::dnd_lift_wrist_type_request_payload();
        gb_init_request(
            channel,
            "01/1d",
            device_codec::SERVICE,
            device_codec::DND_LIFT_WRIST_TYPE_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("01/1d", "01/1d is not advertised");
    }

    // Notification capabilities and constraints. `GetNotificationConstraintsRequest` needs
    // `02/01` and protocol version 2 (`HuaweiState.supportsNotificationAlert`). The capabilities
    // read is gated on `supportsPromptPushMessage()`, which reads the byte the `02/05` reply
    // itself stores and defaults to `0xFF` (`HuaweiState.java:54`, `:879-887`); bit 1 of `0xFF`
    // is set, so Gadgetbridge never queues the read on a first run and this host, which has no
    // such store either, mirrors that.
    gb_init_skip(
        "02/05",
        "no stored notification-capabilities byte (Gadgetbridge defaults to 0xFF)",
    );
    if context.protocol_version_two()
        && context.command(
            device_codec::NOTIFICATIONS_SERVICE,
            device_codec::NOTIFICATION_ALERT_COMMAND,
        )
    {
        let payload = device_codec::notification_constraints_request_payload();
        gb_init_request(
            channel,
            "02/02",
            device_codec::NOTIFICATIONS_SERVICE,
            device_codec::NOTIFICATION_CONSTRAINTS_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip(
            "02/02",
            "02/01 is not advertised, or protocol version is not 2",
        );
    }

    // 27/01 WatchfaceParams.
    if context.command(watchface_codec::SERVICE, watchface_codec::PARAMETERS) {
        let payload = watchface_codec::parameters_request().payload;
        gb_init_request(
            channel,
            "27/01",
            watchface_codec::SERVICE,
            watchface_codec::PARAMETERS,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("27/01", "27/01 is not advertised");
    }

    // 2A/06 AppInfoParams.
    if context.command(apps_codec::SERVICE, apps_codec::PARAMETERS) {
        let payload = apps_codec::parameters_request().payload;
        gb_init_request(
            channel,
            "2a/06",
            apps_codec::SERVICE,
            apps_codec::PARAMETERS,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("2a/06", "2a/06 is not advertised");
    }

    // 01/21 GetDefaultSwitch.
    if context.command(device_codec::SERVICE, device_codec::DEFAULT_SWITCH_COMMAND) {
        let payload = device_codec::default_switch_request_payload();
        gb_init_request(
            channel,
            "01/21",
            device_codec::SERVICE,
            device_codec::DEFAULT_SWITCH_COMMAND,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("01/21", "01/21 is not advertised");
    }

    // 25/04 MusicInfoParams and 25/0D ExtendedMusicInfoParams: both gated on
    // `supportsMusicUploading()` (`25/04`), which is also what makes 25/0d reachable.
    let music = context.command(music_codec::SERVICE, music_codec::INFO);
    if music {
        let payload = music_codec::info_request().payload;
        gb_init_request(
            channel,
            "25/04",
            music_codec::SERVICE,
            music_codec::INFO,
            &payload,
            deadline,
        )
        .await;
        let payload = music_codec::extended_info_request().payload;
        gb_init_request(
            channel,
            "25/0d",
            music_codec::SERVICE,
            music_codec::EXTENDED_INFO,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("25/04", "25/04 is not advertised");
        gb_init_skip("25/0d", "25/04 is not advertised");
    }

    // 03/02 GetContactsCount: `supportsContacts()` gates on `03/01`.
    if context.command(contacts_codec::SERVICE, 0x01) {
        let payload = contacts_codec::request().payload;
        gb_init_request(
            channel,
            "03/02",
            contacts_codec::SERVICE,
            contacts_codec::CAPACITY,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("03/02", "service 0x03 is not advertised");
    }

    // 09/15 GetOTAChangeLog: expanded bit 52 and a known OTA software version. This host never
    // reads an OTA version, so the second half of Gadgetbridge's gate can never hold.
    if context.bit(ExpandedCapability::OTA_CHANGELOG) {
        gb_init_skip("09/15", "the watch's OTA software version was never read");
    } else {
        gb_init_skip("09/15", "expanded bit 52 is not set");
    }

    // 17/15 GetWorkoutCapability.
    if context.command(workout_codec::SERVICE, workout_codec::COMMAND_CAPABILITY) {
        let payload = workout_codec::supports_new_steps_request();
        gb_init_request(
            channel,
            "17/15",
            workout_codec::SERVICE,
            workout_codec::COMMAND_CAPABILITY,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("17/15", "17/15 is not advertised");
    }

    // 08/03 GetEventAlarmList and 08/04 GetSmartAlarmList.
    if context.command(alarms_codec::SERVICE, alarms_codec::EVENT_ALARMS) {
        let payload = alarms_codec::event_alarms_request().payload;
        gb_init_request(
            channel,
            "08/03",
            alarms_codec::SERVICE,
            alarms_codec::EVENT_ALARMS,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("08/03", "08/03 is not advertised");
    }
    if context.command(alarms_codec::SERVICE, alarms_codec::EVENT_ALARMS)
        && context.command(alarms_codec::SERVICE, SMART_ALARM_GATE)
    {
        let payload = alarms_codec::smart_alarm_request().payload;
        gb_init_request(
            channel,
            "08/04",
            alarms_codec::SERVICE,
            alarms_codec::SMART_ALARM,
            &payload,
            deadline,
        )
        .await;
    } else {
        gb_init_skip("08/04", "08/03 and 08/02 are not both advertised");
    }
}

/// Sends one init-queue step and logs only its name, whether it was answered and the `7f` code.
///
/// Same rule as the configure and main-device steps: a watch error is a protocol status, not key
/// material, and a failed step never stops the connection. The reply is not parsed: the experiment
/// asks whether the step changes the session, not what the watch answered.
///
/// Every unsolicited push is skipped while the step waits. The account command and the agreement
/// write make the watch start phone-side traffic (`37/04` DictData, `0f/04` Weather, `37/01`
/// DataSync); a step must log and continue, not fail the session because the watch chose to talk.
async fn gb_init_request(
    channel: &mut EncryptedChannel,
    step: &'static str,
    service: u8,
    command: u8,
    payload: &[u8],
    deadline: Instant,
) {
    let request = EncryptedRequest::new(service, command, payload)
        .ignore_unsolicited()
        .with_deadline(deadline)
        .with_timeout(GB_INIT_STEP_TIMEOUT);
    match channel.try_request(request).await {
        Ok(reply) => {
            let code = status_code(&reply.payload);
            tracing::debug!(step = %step, ok = code.is_none(), code = ?code, "gb-init");
        }
        Err(error) => {
            tracing::debug!(step = %step, ok = false, %error, "gb-init");
        }
    }
}

/// Logs an init-queue step Gadgetbridge's own gate would have skipped.
fn gb_init_skip(step: &'static str, gate: &'static str) {
    tracing::debug!(step = %step, skipped = %gate, "gb-init");
}

/// Runs Gadgetbridge's post-auth configure step once, for the approved experiment.
///
/// Port of the `initRequestQueue` in `HuaweiSupportProvider.initializeDeviceConfigure`
/// (`service/devices/huawei/HuaweiSupportProvider.java:830-834`): `GetProductInformationRequest`
/// (`01/07`), `SetTimeRequest(this, true)` (`01/05`) and `GetBatteryLevelRequest` (`01/08`), in that
/// order, then the supported-services discovery the caller already runs. Gadgetbridge re-sends
/// `01/05` when the watch's reported time differs by even one second
/// (`SetTimeRequest.processResponse`); this experiment sends it once, so the effect of the step
/// stays one variable.
///
/// The time comes from the run's [`Clock`] and the machine's zone offset, encoded exactly as
/// `DeviceConfig.TimeRequest` over `HuaweiUtil.getTimeAndZoneId`
/// ([`huabridge_proto::codec::device::set_time_payload`]). Nothing on the wire is logged: one debug
/// line per step carries the command and whether the watch answered.
async fn run_configure_experiment(
    channel: &mut EncryptedChannel,
    clock: &dyn Clock,
    deadline: Instant,
) {
    let product = device_codec::product_information_request_payload();
    configure_step(
        channel,
        "01/07",
        device_codec::PRODUCT_INFORMATION_COMMAND,
        &product,
        deadline,
    )
    .await;

    let now = clock.now();
    let zone_offset = chrono::TimeZone::offset_from_utc_datetime(&chrono::Local, &now.naive_utc())
        .local_minus_utc();
    let time = device_codec::set_time_payload(now.timestamp(), zone_offset);
    configure_step(
        channel,
        "01/05",
        device_codec::SET_TIME_COMMAND,
        &time,
        deadline,
    )
    .await;

    let battery = device_codec::battery_request_payload();
    configure_step(
        channel,
        "01/08",
        device_codec::BATTERY_COMMAND,
        &battery,
        deadline,
    )
    .await;
}

/// Sends one configure command and logs only the step name and whether it was answered.
///
/// A watch error reply is a protocol status (`7f`), not key material, so it is logged by code. A
/// failed request does not stop the connection: the experiment asks whether the *step* changes the
/// session limit, and the caller's own stage reports any real failure. The event text is
/// `configure` plus the fields, so a trace line reads `configure step=01/05 ok=true`.
async fn configure_step(
    channel: &mut EncryptedChannel,
    step: &'static str,
    command: u8,
    payload: &[u8],
    deadline: Instant,
) {
    let request =
        EncryptedRequest::new(device_codec::SERVICE, command, payload).with_deadline(deadline);
    match channel.request(request).await {
        Ok(reply) => {
            let code = status_code(&reply.payload);
            tracing::debug!(step = %step, ok = code.is_none(), code = ?code, "configure");
        }
        Err(error) => {
            tracing::debug!(step = %step, ok = false, %error, "configure");
        }
    }
}

/// The `7f` status of a configure reply, when it carries one that is not `100000` (OK).
fn status_code(payload: &[u8]) -> Option<u32> {
    let tlv = Tlv::parse(payload).ok()?;
    let value = tlv.first(0x7f)?;
    let code = value.get(value.len().saturating_sub(4)..)?;
    let bytes: [u8; 4] = code.try_into().ok()?;
    let code = u32::from_be_bytes(bytes);
    (code != 0x0001_86a0).then_some(code)
}

/// Validates the link-parameters fields the authentication needs.
///
/// Port of the guards at the top of `HuaweiAuthenticationCoordinator.authenticate`.
fn check_link_parameters(parameters: &LinkParameters) -> Result<u8, ConnectError> {
    let support_type = parameters
        .device_support_type
        .ok_or(ConnectError::MissingSupportType)?;
    if support_type > 0x04 {
        return Err(ConnectError::UnsupportedSupportType(support_type));
    }
    if parameters.slice_size.is_none_or(|size| size == 0) {
        return Err(ConnectError::MissingSliceSize);
    }
    if !(0x01..=0x04).contains(&parameters.authentication_version) {
        return Err(ConnectError::UnsupportedAuthenticationVersion(
            parameters.authentication_version,
        ));
    }
    if !matches!(parameters.encryption_method, 0x00 | 0x01) {
        return Err(ConnectError::UnsupportedEncryptionMethod(
            parameters.encryption_method,
        ));
    }
    Ok(support_type)
}

/// Chooses the pairing intent from the stored credential state.
///
/// Port of the `intent`/`allowBind` branch in `WatchConnection.open`.
fn choose_intent(
    lifecycle: &CredentialLifecycle<'_>,
    account: &Account,
    device_address: Option<&str>,
    intent: SessionIntent,
) -> Result<PairingIntent, ConnectError> {
    if lifecycle
        .verified_credential(account.id(), device_address)?
        .is_some()
    {
        return Ok(PairingIntent::Reconnect);
    }
    match intent {
        SessionIntent::Pair(BindConsent::Confirmed) => {
            if lifecycle
                .pending_credential(account.id(), device_address)?
                .is_some()
            {
                Ok(PairingIntent::ResumeBind)
            } else {
                Ok(PairingIntent::FirstBind)
            }
        }
        SessionIntent::Pair(BindConsent::Refused) => Err(ConnectError::BindNotConfirmed),
        SessionIntent::Fetch(_) => Err(ConnectError::CredentialRequired),
        SessionIntent::UploadMusic => Err(ConnectError::CredentialRequired),
        SessionIntent::MusicManage => Err(ConnectError::CredentialRequired),
        SessionIntent::WatchfaceManage => Err(ConnectError::CredentialRequired),
    }
}

/// Applies the per-intent credential rules from `HuaweiAuthenticationCoordinator.authenticate`.
fn check_credential_state(
    lifecycle: &CredentialLifecycle<'_>,
    account: &Account,
    device_address: Option<&str>,
    pairing_intent: PairingIntent,
    path: AuthPath,
    selected_mode: AuthenticationMode,
) -> Result<(), ConnectError> {
    let account_id = account.id();
    match pairing_intent {
        PairingIntent::Reconnect => {
            if lifecycle
                .verified_credential(account_id, device_address)?
                .is_none()
            {
                return Err(ConnectError::MissingSecretKey);
            }
            match lifecycle.verified_authentication_mode(account_id, device_address)? {
                None => Err(CredentialLifecycleError::AuthenticationModeUnavailable.into()),
                Some(stored) if stored != selected_mode => {
                    Err(CredentialLifecycleError::CredentialModeMismatch.into())
                }
                Some(_) => Ok(()),
            }
        }
        PairingIntent::ResumeBind => {
            if path != AuthPath::HiChain {
                return Err(CredentialLifecycleError::PendingCredentialExists.into());
            }
            if lifecycle
                .verified_credential(account_id, device_address)?
                .is_some()
            {
                return Err(CredentialLifecycleError::CredentialAlreadyVerified.into());
            }
            if lifecycle
                .pending_credential(account_id, device_address)?
                .is_none()
            {
                return Err(CredentialLifecycleError::NoPendingCredential.into());
            }
            if lifecycle.pending_authentication_mode(account_id, device_address)?
                != Some(selected_mode)
            {
                return Err(CredentialLifecycleError::CredentialModeMismatch.into());
            }
            Ok(())
        }
        PairingIntent::FirstBind => {
            if lifecycle
                .verified_credential(account_id, device_address)?
                .is_some()
            {
                return Err(CredentialLifecycleError::CredentialAlreadyVerified.into());
            }
            if lifecycle
                .pending_credential(account_id, device_address)?
                .is_some()
            {
                return Err(CredentialLifecycleError::PendingCredentialExists.into());
            }
            Ok(())
        }
    }
}

/// What one finished authentication produced.
struct AuthOutcome {
    session_key: SessionKey,
    encryption_counter: u32,
}

/// Everything the three authentication paths share.
struct AuthContext<'a> {
    channel: &'a mut Channel,
    parameters: &'a LinkParameters,
    identity: &'a ClientIdentity,
    intent: PairingIntent,
    selected_mode: AuthenticationMode,
    account_id: &'a str,
    device_address: Option<&'a str>,
    lifecycle: &'a CredentialLifecycle<'a>,
    random: &'a dyn SecureRandom,
    request_id_start: u64,
    deadline: Instant,
    bond_policy: LegacyBondPolicy,
}

/// Runs the negotiated B2 state machine.
///
/// Port of the `switch path` in `HuaweiAuthenticationCoordinator.authenticate`.
async fn authenticate(
    context: AuthContext<'_>,
    path: AuthPath,
) -> Result<AuthOutcome, ConnectError> {
    match path {
        AuthPath::HiChain => authenticate_hichain(context).await,
        AuthPath::Legacy => authenticate_legacy(context).await,
        AuthPath::HiChainLite => authenticate_lite(context).await,
    }
}

/// Classic HiChain op 1 + op 2 (`01/28`).
///
/// Port of the `case .hiChain` branch; the pending token is persisted before the message it
/// belongs to is sent, and promotion happens only on [`AuthEvent::PeerProofsVerified`].
async fn authenticate_hichain(context: AuthContext<'_>) -> Result<AuthOutcome, ConnectError> {
    let AuthContext {
        channel,
        parameters,
        identity,
        intent,
        selected_mode,
        account_id,
        device_address,
        lifecycle,
        random,
        request_id_start,
        deadline,
        ..
    } = context;
    let stored = match intent {
        PairingIntent::FirstBind => None,
        PairingIntent::Reconnect => lifecycle.verified_credential(account_id, device_address)?,
        PairingIntent::ResumeBind => lifecycle.pending_credential(account_id, device_address)?,
    };
    let pin = if intent == PairingIntent::FirstBind {
        Some(fetch_pin(channel, parameters, deadline).await?)
    } else {
        None
    };
    let self_auth_id = identity.self_auth_id();
    let mut counter = request_id_start;
    let mut next_request_id = move || {
        let id = counter;
        counter = counter.saturating_add(1);
        id
    };
    let mut flow = ClassicFlow::new(
        intent,
        pin.as_ref(),
        &self_auth_id,
        stored.as_ref(),
        random,
        &mut next_request_id,
    )?;
    let mut progress = flow.start()?;
    loop {
        match progress {
            ClassicProgress::Send { request, events } => {
                apply_events(events, lifecycle, account_id, device_address, selected_mode)?;
                let matcher = |message: &Message| {
                    request
                        .matches(message)
                        .map_err(|error| ChannelError::Matcher(error.to_string()))
                };
                let reply = channel
                    .request(
                        Request::new(classic::SERVICE, classic::COMMAND, request.payload())
                            .with_correlation(request.correlation_id())
                            .with_matcher(&matcher)
                            .with_deadline(deadline),
                    )
                    .await
                    .map_err(|error| stage_channel(ConnectStage::Authenticating, error))?;
                progress = flow.receive(&reply.payload).map_err(AuthError::from)?;
            }
            ClassicProgress::Complete {
                session_key,
                events,
            } => {
                apply_events(events, lifecycle, account_id, device_address, selected_mode)?;
                return Ok(AuthOutcome {
                    session_key,
                    encryption_counter: 0,
                });
            }
        }
    }
}

/// Legacy `01/13` digest authentication.
///
/// Port of `authenticateLegacy`; only `Reconnect` is reachable for a watch that already bound.
async fn authenticate_legacy(context: AuthContext<'_>) -> Result<AuthOutcome, ConnectError> {
    let stored = stored_for_intent(&context)?;
    let serial = context.identity.bond_serial();
    let address = context.identity.bond_address();
    let mut flow = LegacyFlow::new(
        context.parameters,
        context.parameters.authentication_algorithm,
        None,
        context.intent,
        stored.as_ref(),
        context.bond_policy,
        &serial,
        &address,
        context.device_address.unwrap_or_default(),
        context.random,
    )?;
    let mut progress = flow.start();
    loop {
        match progress {
            LegacyProgress::Send { message, events } => {
                apply_events(
                    events,
                    context.lifecycle,
                    context.account_id,
                    context.device_address,
                    context.selected_mode,
                )?;
                let reply = context
                    .channel
                    .request(
                        Request::new(message.service, message.command, &message.payload)
                            .with_deadline(context.deadline),
                    )
                    .await
                    .map_err(|error| stage_channel(ConnectStage::Authenticating, error))?;
                progress = flow.receive(&reply.payload).map_err(AuthError::from)?;
            }
            LegacyProgress::Complete(authenticated) => {
                return Ok(AuthOutcome {
                    session_key: authenticated.session_key,
                    encryption_counter: authenticated.encryption_counter,
                });
            }
        }
    }
}

/// HiChain Lite (`01/2c`, `01/13`, `01/0f`, `01/0e`).
///
/// Port of `authenticateHiChainLite`.
async fn authenticate_lite(context: AuthContext<'_>) -> Result<AuthOutcome, ConnectError> {
    let stored = stored_for_intent(&context)?;
    let serial = context.identity.bond_serial();
    let address = context.identity.bond_address();
    let mut flow = LiteFlow::new(
        context.parameters,
        context.parameters.authentication_algorithm,
        None,
        context.intent,
        stored.as_ref(),
        &serial,
        &address,
        context.device_address.unwrap_or_default(),
        context.random,
    )?;
    let mut progress = flow.start();
    loop {
        match progress {
            LiteProgress::Send { message, events } => {
                apply_events(
                    events,
                    context.lifecycle,
                    context.account_id,
                    context.device_address,
                    context.selected_mode,
                )?;
                let reply = context
                    .channel
                    .request(
                        Request::new(message.service, message.command, &message.payload)
                            .with_deadline(context.deadline),
                    )
                    .await
                    .map_err(|error| stage_channel(ConnectStage::Authenticating, error))?;
                progress = flow.receive(&reply.payload).map_err(AuthError::from)?;
            }
            LiteProgress::Complete(authenticated) => {
                return Ok(AuthOutcome {
                    session_key: authenticated.session_key,
                    encryption_counter: authenticated.encryption_counter,
                });
            }
        }
    }
}

/// The stored credential for a legacy or Lite flow.
fn stored_for_intent(context: &AuthContext<'_>) -> Result<Option<AuthToken>, ConnectError> {
    match context.intent {
        PairingIntent::FirstBind => Ok(None),
        PairingIntent::Reconnect => Ok(context
            .lifecycle
            .verified_credential(context.account_id, context.device_address)?),
        // Resuming is defined only for classic HiChain; the credential guard rejects it earlier.
        PairingIntent::ResumeBind => Err(ConnectError::IntentPathMismatch),
    }
}

/// Fetches and decrypts the on-watch PIN (`01/2c`).
///
/// Port of `HuaweiAuthenticationCoordinator.fetchPINCode`.
async fn fetch_pin(
    channel: &mut Channel,
    parameters: &LinkParameters,
    deadline: Instant,
) -> Result<huabridge_proto::crypto::pin::Pin, ConnectError> {
    let payload = legacy_auth::pin_code_request_payload();
    let reply = channel
        .request(
            Request::new(
                legacy_auth::SERVICE,
                legacy_auth::PIN_CODE_COMMAND,
                &payload,
            )
            .with_deadline(deadline),
        )
        .await
        .map_err(|error| stage_channel(ConnectStage::Authenticating, error))?;
    Ok(legacy_auth::parse_pin_code(
        &reply.payload,
        parameters.authentication_version,
        parameters.encryption_method,
    )?)
}

/// Persists or promotes a credential event.
///
/// The caller applies these before the next message is written, which is how the pending token
/// survives an interrupted bind. Only [`AuthEvent::PeerProofsVerified`] promotes.
fn apply_events(
    events: Vec<AuthEvent>,
    lifecycle: &CredentialLifecycle<'_>,
    account_id: &str,
    device_address: Option<&str>,
    mode: AuthenticationMode,
) -> Result<(), ConnectError> {
    for event in events {
        match event {
            AuthEvent::PendingCredentialIssued(token) => {
                lifecycle.begin_registration(&token, account_id, device_address, Some(&mode))?
            }
            AuthEvent::PeerProofsVerified => {
                lifecycle.promote_pending(
                    account_id,
                    device_address,
                    PromotionEvidence::ClassicHiChainBindProofsVerified,
                )?;
            }
            AuthEvent::SessionKey(_) => {}
        }
    }
    Ok(())
}

/// Sends `1a/05` and classifies the answer.
///
/// Port of `HuaweiSameAccountPairingFlow.submitSameAccount` and the timeout branch of
/// `PairingClient.pairSameAccount`.
async fn submit_account(
    channel: &mut EncryptedChannel,
    account: &Account,
    capabilities: &SessionCapabilities,
) -> Result<AccountSubmissionReport, ConnectError> {
    let payload = account::request_payload(account.id(), &capabilities.capabilities)?;
    let reply = channel
        .request(
            EncryptedRequest::new(account::SERVICE, account::COMMAND, &payload)
                .ignore_unsolicited(),
        )
        .await;
    match reply {
        Ok(reply) => {
            let _assessment = account::assess_response(&reply.payload).map_err(|source| {
                ConnectError::Protocol {
                    stage: ConnectStage::AccountSubmission,
                    detail: source,
                }
            })?;
            Ok(AccountSubmissionReport {
                response: AccountResponse::ReceivedButUnclassified,
            })
        }
        // Authentication already succeeded and the credential is stored; only the reply is
        // missing, which the Swift CLI reports instead of failing the run.
        Err(ChannelError::Timeout) => Ok(AccountSubmissionReport {
            response: AccountResponse::SentNoReplyBeforeTimeout,
        }),
        Err(error) => Err(stage_channel(ConnectStage::AccountSubmission, error)),
    }
}

/// Wraps a codec failure with its stage.
fn stage_security(stage: ConnectStage, error: SecurityError) -> ConnectError {
    ConnectError::Security {
        stage,
        detail: error,
    }
}

/// Wraps a channel failure with its stage, turning the shared deadline into a timeout.
fn stage_channel(stage: ConnectStage, error: ChannelError) -> ConnectError {
    match error {
        ChannelError::Timeout => ConnectError::Timeout { stage },
        other => ConnectError::Channel {
            stage,
            detail: other,
        },
    }
}

fn emit(progress: &mut Option<&mut dyn ProgressSink>, event: ProgressEvent) {
    if let Some(sink) = progress.as_deref_mut() {
        sink.event(event);
    }
}

/// A connected, authenticated session with its capability map.
///
/// Port of `AuthenticatedWatchConnection` (`macos/Sources/HuaweiFitCLI/WatchConnection.swift`).
pub struct AuthenticatedSession {
    profile: DeviceProfile,
    pairing_intent: PairingIntent,
    request_intent: SessionIntent,
    authentication_path: AuthPath,
    support_type: u8,
    authentication_mode: u8,
    authentication_version: u8,
    encryption_method: u8,
    device_status: Option<u8>,
    capabilities: SessionCapabilities,
    channel: EncryptedChannel,
    account_report: Option<AccountSubmissionReport>,
}

impl AuthenticatedSession {
    /// The model profile the session was opened for.
    #[must_use]
    pub fn profile(&self) -> &DeviceProfile {
        &self.profile
    }

    /// The pairing intent the credential state selected.
    #[must_use]
    pub const fn pairing_intent(&self) -> PairingIntent {
        self.pairing_intent
    }

    /// The pairing intent's CLI name: `firstBind`, `resumeBind` or `reconnect`.
    #[must_use]
    pub const fn pairing_intent_name(&self) -> &'static str {
        self.pairing_intent.as_str()
    }

    /// What the caller asked for.
    #[must_use]
    pub const fn request_intent(&self) -> SessionIntent {
        self.request_intent
    }

    /// The negotiated authentication path.
    #[must_use]
    pub const fn authentication_path(&self) -> AuthPath {
        self.authentication_path
    }

    /// The link-parameters device support type.
    #[must_use]
    pub const fn support_type(&self) -> u8 {
        self.support_type
    }

    /// The auth-mode byte sent in `01/33` (`0x00`, `0x02` or `0x04`).
    #[must_use]
    pub const fn authentication_mode(&self) -> u8 {
        self.authentication_mode
    }

    /// The link-parameters authentication version.
    #[must_use]
    pub const fn authentication_version(&self) -> u8 {
        self.authentication_version
    }

    /// The negotiated encryption method (AES-GCM on the Fit 4).
    #[must_use]
    pub const fn encryption_method(&self) -> u8 {
        self.encryption_method
    }

    /// The `01/16` device status value, when the watch reported one.
    #[must_use]
    pub const fn device_status(&self) -> Option<u8> {
        self.device_status
    }

    /// The discovered capability map with the profile's quirks.
    #[must_use]
    pub fn capabilities(&self) -> &SessionCapabilities {
        &self.capabilities
    }

    /// The `1a/05` report: `pair`'s own submission, or the one every connection sends before the
    /// intent's first command. Absent only when the watch does not advertise both account
    /// commands or the submission was turned off.
    #[must_use]
    pub const fn account_report(&self) -> Option<AccountSubmissionReport> {
        self.account_report
    }

    /// The encrypted channel, for the area readers.
    #[must_use]
    pub fn channel(&self) -> &EncryptedChannel {
        &self.channel
    }

    /// Mutable encrypted channel, for the area readers.
    #[must_use]
    pub fn channel_mut(&mut self) -> &mut EncryptedChannel {
        &mut self.channel
    }

    /// Sends one encrypted request and returns its decrypted reply.
    ///
    /// # Errors
    ///
    /// Every [`ChannelError`].
    pub async fn request(
        &mut self,
        request: EncryptedRequest<'_>,
    ) -> Result<Message, ChannelError> {
        self.channel.request(request).await
    }

    /// Writes one command without waiting for a reply.
    ///
    /// # Errors
    ///
    /// Every [`ChannelError`].
    pub async fn send(
        &mut self,
        service: u8,
        command: u8,
        payload: &[u8],
    ) -> Result<(), ChannelError> {
        self.channel.send(service, command, payload, true).await
    }

    /// Closes the link.
    pub async fn close(&mut self) {
        self.channel.close().await;
    }

    /// True when neither time, settings, sync nor reset was written.
    ///
    /// Always true: the policy refuses every such command, and the session only sends the flow in
    /// `docs/fit4-connection-flow.md`.
    #[must_use]
    pub const fn settings_or_time_written(&self) -> bool {
        false
    }
}

impl std::fmt::Debug for AuthenticatedSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuthenticatedSession")
            .field("profile", &self.profile.id)
            .field("pairing_intent", &self.pairing_intent)
            .field("authentication_path", &self.authentication_path)
            .field("support_type", &self.support_type)
            .field("authentication_version", &self.authentication_version)
            .field("capabilities", &self.capabilities)
            .field("account_report", &self.account_report)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod stale_pairing_tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::credentials::CredentialError;

    const ACCOUNT: &str = "12345678901234567890";
    const ADDRESS: &str = "AA:BB:CC:DD:EE:FF";

    /// Minimal in-memory store: the classifiers only read the credential slots.
    type RecordKey = (String, Option<String>);

    #[derive(Default)]
    struct Records(Mutex<HashMap<RecordKey, Vec<u8>>>);

    impl CredentialStore for Records {
        fn read(
            &self,
            slot: crate::credentials::CredentialSlot,
            device_address: Option<&str>,
        ) -> Result<Option<Vec<u8>>, CredentialError> {
            Ok(self
                .0
                .lock()
                .expect("records")
                .get(&(slot.as_str().to_owned(), device_address.map(str::to_owned)))
                .cloned())
        }

        fn write(
            &self,
            slot: crate::credentials::CredentialSlot,
            device_address: Option<&str>,
            value: &[u8],
        ) -> Result<(), CredentialError> {
            self.0.lock().expect("records").insert(
                (slot.as_str().to_owned(), device_address.map(str::to_owned)),
                value.to_vec(),
            );
            Ok(())
        }

        fn delete(
            &self,
            slot: crate::credentials::CredentialSlot,
            device_address: Option<&str>,
        ) -> Result<(), CredentialError> {
            self.0
                .lock()
                .expect("records")
                .remove(&(slot.as_str().to_owned(), device_address.map(str::to_owned)));
            Ok(())
        }

        fn backup(&self, _label: &str) -> Result<Option<String>, CredentialError> {
            Ok(None)
        }
    }

    fn fit4_mode() -> AuthenticationMode {
        AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 4,
            authentication_mode: 4,
        }
    }

    /// A store with a verified classic HiChain credential for `ADDRESS`.
    fn verified_store() -> Records {
        let store = Records::default();
        let lifecycle = CredentialLifecycle::new(&store);
        lifecycle
            .begin_registration(
                &AuthToken::new(vec![0x11; 32]),
                ACCOUNT,
                Some(ADDRESS),
                Some(&fit4_mode()),
            )
            .expect("register");
        lifecycle
            .promote_pending(
                ACCOUNT,
                Some(ADDRESS),
                PromotionEvidence::ClassicHiChainBindProofsVerified,
            )
            .expect("promote");
        store
    }

    fn account() -> Account {
        Account::new(ACCOUNT).expect("valid account")
    }

    fn refused(step: u8) -> ConnectError {
        ConnectError::Authentication(AuthError::Classic(ClassicError::PeerRefused {
            step,
            code: -1,
            reason: None,
        }))
    }

    #[test]
    fn a_step_one_refusal_with_a_verified_credential_is_stale() {
        let store = verified_store();
        let error = stored_credential_rejection(
            SessionIntent::Fetch(Area::Capabilities),
            &store,
            &account(),
            Some(ADDRESS),
            refused(1),
        );
        assert_eq!(
            error,
            ConnectError::StoredCredentialRejected {
                stage: ConnectStage::Authenticating
            }
        );
        assert!(is_stale_pairing_rejection(&refused(1)));
        assert!(is_stale_pairing_rejection(&ConnectError::Authentication(
            AuthError::Classic(ClassicError::PeerProofRejected)
        )));
    }

    #[test]
    fn a_later_step_refusal_is_never_stale() {
        assert!(!is_stale_pairing_rejection(&refused(2)));
        let store = verified_store();
        let error = stored_credential_rejection(
            SessionIntent::Fetch(Area::Capabilities),
            &store,
            &account(),
            Some(ADDRESS),
            refused(2),
        );
        assert_eq!(error, refused(2), "a later step keeps its own error");
    }

    #[test]
    fn a_step_one_refusal_without_a_verified_credential_is_never_stale() {
        let store = Records::default();
        let error = stored_credential_rejection(
            SessionIntent::Fetch(Area::Capabilities),
            &store,
            &account(),
            Some(ADDRESS),
            refused(1),
        );
        assert_eq!(error, refused(1));
    }

    #[test]
    fn a_pair_attempt_keeps_its_own_error() {
        let store = verified_store();
        let error = stored_credential_rejection(
            SessionIntent::Pair(BindConsent::Confirmed),
            &store,
            &account(),
            Some(ADDRESS),
            refused(1),
        );
        assert_eq!(error, refused(1));
    }

    #[test]
    fn an_explicit_datasync_reply_option_wins_over_the_environment() {
        // The CLI passes no option and reads the environment; tests and the desktop pass one.
        assert_eq!(
            effective_datasync_reply(Some(DataSyncReply::Ack)),
            DataSyncReply::Ack
        );
        assert_eq!(
            effective_datasync_reply(Some(DataSyncReply::Off)),
            DataSyncReply::Off
        );
        assert_eq!(
            effective_datasync_reply(Some(DataSyncReply::Gadgetbridge)),
            DataSyncReply::Gadgetbridge
        );
    }
}

#[cfg(test)]
mod unreachable_tests {
    use super::*;

    #[test]
    fn a_dead_link_is_unreachable_and_a_rejection_is_not() {
        // The live failure: the helper could not open or answer the RFCOMM channel.
        assert!(ConnectError::Transport(TransportError::Timeout).is_unreachable());
        assert!(ConnectError::Transport(TransportError::Closed).is_unreachable());
        assert!(
            ConnectError::Transport(TransportError::Failed(
                "RFCOMM Channel connected: result: 0x38f".to_owned()
            ))
            .is_unreachable()
        );

        // A silent watch before the transaction key exists.
        for stage in [
            ConnectStage::LinkParameters,
            ConnectStage::DeviceStatus,
            ConnectStage::Negotiation,
            ConnectStage::Authenticating,
        ] {
            assert!(
                ConnectError::Timeout { stage }.is_unreachable(),
                "{stage} timed out before a session"
            );
        }

        // A rejection proves the watch answered, and has its own repair ("pair again").
        assert!(
            !ConnectError::StoredCredentialRejected {
                stage: ConnectStage::Authenticating
            }
            .is_unreachable()
        );
        // A post-session failure is not a link problem: the link reached the watch.
        assert!(
            !ConnectError::Timeout {
                stage: ConnectStage::Capabilities
            }
            .is_unreachable()
        );
        assert!(
            !ConnectError::Timeout {
                stage: ConnectStage::AccountSubmission
            }
            .is_unreachable()
        );
        assert!(
            !ConnectError::Transport(TransportError::PermissionDenied).is_unreachable(),
            "a missing Bluetooth grant needs System Settings, not closing Huawei Health"
        );
        assert!(
            !ConnectError::Transport(TransportError::NotFound("watch".to_owned())).is_unreachable()
        );
    }
}

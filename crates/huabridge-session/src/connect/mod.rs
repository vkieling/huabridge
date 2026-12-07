//! Connect, authenticate and capability-discovery orchestration.
//!
//! The sequence is the one documented in
//! `docs/fit4-connection-flow.md`:
//!
//! link parameters → device status → security negotiation → intent choice → B2 state machine →
//! encrypted capability discovery → account submission.
//!
//! The intent is chosen from the credential state: a verified credential
//! reconnects, a pending one resumes the bind, nothing stored starts a first bind — and a first
//! bind runs only when the caller asked for `pair` and confirmed it. `fetch` never binds and never
//! fetches a PIN.
//!
//! Every authenticated connection submits the account (`1a/05`) after capability discovery: its
//! absence was the Fit 4's ~26 s
//! connection cut (`docs/data/fit4-observed.md` quirk 8). The CLI's diagnostics-only
//! `--no-submit-account` flag turns the step off per invocation. A `pair` run keeps its own
//! submission and never sends it twice.

mod auth;
mod error;
mod flow;
mod options;
mod pair;
mod progress;

use huabridge_devices::profile::DeviceProfile;
use huabridge_proto::auth::path::{AuthPath, PairingIntent};
use huabridge_proto::message::Message;
use huabridge_proto::policy::{Area, Intent};
use huabridge_transport::Transport;

use crate::account::Account;
use crate::capabilities::SessionCapabilities;
use crate::channel::{ChannelError, EncryptedChannel, EncryptedRequest};
use crate::clock::Clock;
use crate::credentials::CredentialStore;

pub use self::error::{AuthError, ConnectError};
pub use self::flow::connect_with;
pub use self::options::{
    ConnectOptions, DEFAULT_OVERALL_TIMEOUT, DEFAULT_TIMEOUT, LIVE_REQUEST_SPACING,
    SHORT_STEP_TIMEOUT,
};
pub use self::pair::{
    PAIR_RECOVERY_PAUSE, PairAttemptFuture, PairConnect, boxed_pair_attempt, pair_recovering,
};
pub use self::progress::{ConnectStage, NullProgress, ProgressEvent, ProgressSink};

/// What the caller asked the session to do.
///
/// The confirmation is part of the intent, so a `Pair` that may not bind cannot be constructed by
/// accident.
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
    /// `alarms update`: reconnect with a verified credential, read the event-alarm list, send one
    /// full-list `08/01` and read the list again.
    AlarmManage,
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
            Self::AlarmManage => Intent::AlarmManage,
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
            Self::AlarmManage => "manage-alarm",
        }
    }
}

/// How the session reports the `1a/05` reply.
///
/// The reply was never
/// captured (`docs/fit4-connection-flow.md`, open points), so a well-formed answer is
/// unclassified, not "accepted".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountResponse {
    /// The watch answered with a well-formed TLV body.
    ReceivedButUnclassified,
    /// Authentication succeeded and the credential is stored; only the reply is missing.
    SentNoReplyBeforeTimeout,
    /// Nothing was sent: the watch advertises neither `1a/05` nor `1a/06`, as the Honor
    /// MagicWatch 2 does. The reference client skips the account request the same way.
    NotAdvertised,
}

impl AccountResponse {
    /// The JSON value the CLI and desktop emit.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReceivedButUnclassified => "receivedButUnclassified",
            Self::SentNoReplyBeforeTimeout => "sentNoReplyBeforeTimeout",
            Self::NotAdvertised => "notAdvertised",
        }
    }

    /// True when the account command was actually sent.
    #[must_use]
    pub const fn was_sent(self) -> bool {
        !matches!(self, Self::NotAdvertised)
    }
}

/// The result of `1a/05` during a `pair` run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSubmissionReport {
    /// What the watch answered.
    pub response: AccountResponse,
    /// Privacy-safe shape of the reply body: tags, lengths and value classes only.
    ///
    /// `None` when no reply arrived before the step timeout. The reply itself was never captured
    /// (`docs/fit4-connection-flow.md`, open points), so this is the one place the diagnostic
    /// evidence run can see what it carried without exporting a value.
    pub reply: Option<huabridge_proto::evidence::PayloadShape>,
}

/// Connects, authenticates and discovers capabilities.
///
/// Records are global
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

/// A connected, authenticated session with its capability map.
///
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
    time_set: bool,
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
    pub fn account_report(&self) -> Option<AccountSubmissionReport> {
        self.account_report.clone()
    }

    /// True when this connection wrote the one `01/05` set-time a legacy `pair` sends.
    ///
    /// Always false for a Fit 4/HiChain session, for a legacy read and for every other intent.
    #[must_use]
    pub const fn time_set(&self) -> bool {
        self.time_set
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

    /// True when this connection wrote the one `01/05` set-time a legacy `pair` sends.
    ///
    /// Settings, sync and reset stay refused by the policy; only time has this one approved write.
    #[must_use]
    pub const fn settings_or_time_written(&self) -> bool {
        self.time_set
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
            .field("time_set", &self.time_set)
            .finish_non_exhaustive()
    }
}

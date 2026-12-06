//! Connection and authentication failures.

use thiserror::Error;

use huabridge_proto::ProtoError;
use huabridge_proto::auth::hichain_classic::ClassicError;
use huabridge_proto::auth::hichain_lite::LiteError;
use huabridge_proto::auth::legacy::LegacyError;
use huabridge_proto::auth::path::PathError;
use huabridge_proto::codec::account::AccountCommandError;
use huabridge_proto::codec::security::SecurityError;
use huabridge_transport::TransportError;

use crate::account::AccountError;
use crate::capabilities::DiscoveryError;
use crate::channel::ChannelError;
use crate::credentials::CredentialLifecycleError;

use super::ConnectStage;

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
        "The watch no longer accepts this computer's stored pairing (it was probably reset, or Huawei Health on your phone reconnected). Run `huabridge-cli pair --confirm-same-account-pair`; it backs up the old record and pairs again."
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
    /// The stage the failure belongs to, for the final
    /// [`ProgressEvent::Failed`](super::ProgressEvent::Failed).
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
                    && match detail {
                        ChannelError::Timeout | ChannelError::Closed => true,
                        ChannelError::Transport(error) => transport_is_unreachable(error),
                        _ => false,
                    }
            }
            _ => false,
        }
    }
}

/// True when the transport failure is the "link was never usable" family.
///
/// A closed write (`Transport::write` after the watch vanished) is the same dead link as a read
/// that returned end of stream; both must count towards the sync's consecutive-unreachable rule.
const fn transport_is_unreachable(error: &TransportError) -> bool {
    matches!(
        error,
        TransportError::Timeout
            | TransportError::Closed
            | TransportError::Busy
            | TransportError::SdpFailed(_)
            | TransportError::Failed(_)
    )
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

//! Authentication-path selection and shared authentication types. Lane B2.
//!
//! Port of `HuaweiAuthenticationPathSelector`, `HuaweiAuthenticationPath` and
//! `HuaweiStoredAuthenticationMode`
//! (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`, `HuaweiCredentials.swift`) and of
//! `HuaweiPairingIntent` (`HuaweiPairingIntent.swift`); spec: `HuaweiBRSupport` /
//! `HuaweiSupportProvider` (`service/devices/huawei/`) and
//! `devices/huawei/HuaweiCrypto.java`.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::codec::security::{self, AuthenticationPath, SecurityError};
use crate::crypto::primitives::{AuthToken, SessionKey};

/// Which authentication exchange the watch and the host agreed on.
///
/// Port of `HuaweiAuthenticationPath` (`HuaweiAuthentication.swift`). The serialised form matches
/// the Swift `rawValue`, which the auth fixtures record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AuthPath {
    /// Support type `0x00`: the unauthenticated `01/13` digest challenge.
    #[serde(rename = "legacy")]
    Legacy,
    /// Negotiated type 1 or 2: HiChain Lite (`01/2c`, `01/13`, `01/0f`, `01/0e`).
    #[serde(rename = "hiChainLite")]
    HiChainLite,
    /// Negotiated `0x0186a0` or a XOR-4 value: classic HiChain 3 (`01/28`).
    #[serde(rename = "hiChain")]
    HiChain,
}

impl AuthPath {
    /// The Swift `rawValue` (`legacy`, `hiChainLite`, `hiChain`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::HiChainLite => "hiChainLite",
            Self::HiChain => "hiChain",
        }
    }
}

/// Path selection rejected the device parameters.
///
/// Port of the throwing branches of `HuaweiAuthenticationPathSelector.select`
/// (`HuaweiAuthentication.swift`).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PathError {
    /// The link parameters advertised a support type Gadgetbridge cannot dispatch.
    #[error("Unsupported Huawei authentication support mode 0x{0:02x}.")]
    UnsupportedMode(u8),
    /// The negotiation reply carried a type that maps to no implemented exchange.
    #[error("Unsupported negotiated Huawei authentication type 0x{0:x}.")]
    UnsupportedNegotiatedType(i32),
}

impl PathError {
    /// The Swift enum case name, as recorded in `fixtures/auth/*.json`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::UnsupportedMode(_) => "unsupportedMode",
            Self::UnsupportedNegotiatedType(_) => "unsupportedNegotiatedType",
        }
    }
}

impl From<SecurityError> for PathError {
    fn from(error: SecurityError) -> Self {
        match error {
            SecurityError::UnsupportedMode(mode) => Self::UnsupportedMode(mode),
            SecurityError::UnsupportedNegotiatedType(value) => {
                Self::UnsupportedNegotiatedType(value)
            }
            // `select_authentication_path` has no other failure branch, but the enum is lane A's.
            // Keep the conversion total without inventing a new Swift error.
            _ => Self::UnsupportedNegotiatedType(-1),
        }
    }
}

impl From<AuthenticationPath> for AuthPath {
    fn from(path: AuthenticationPath) -> Self {
        match path {
            AuthenticationPath::Legacy => Self::Legacy,
            AuthenticationPath::HiChainLite => Self::HiChainLite,
            AuthenticationPath::HiChain => Self::HiChain,
        }
    }
}

/// Classifies Gadgetbridge's dispatch choice.
///
/// Port of `HuaweiAuthenticationPathSelector.select(deviceSupportType:negotiatedAuthType:)`
/// (`HuaweiAuthentication.swift`); spec: Gadgetbridge's `isHiChain3` XOR rule in
/// `HuaweiBRSupport`/`HuaweiSupportProvider`. Support type `0x00` is always legacy; `0x01`–`0x04`
/// need a negotiated type and route `0x0186a0`, `0x01 ^ 0x04` and `0x02 ^ 0x04` to classic HiChain.
///
/// The rule itself lives in [`crate::codec::security::select_authentication_path`] (lane A); this
/// wrapper gives the auth modules a lane-local path type and error.
///
/// # Errors
///
/// [`PathError::UnsupportedMode`] for support types outside `0x00`–`0x04`, and
/// [`PathError::UnsupportedNegotiatedType`] when the negotiated type is missing or unknown.
pub fn select(
    device_support_type: u8,
    negotiated_auth_type: Option<i32>,
) -> Result<AuthPath, PathError> {
    security::select_authentication_path(device_support_type, negotiated_auth_type)
        .map(AuthPath::from)
        .map_err(PathError::from)
}

/// The pairing action the caller asked for.
///
/// Port of `HuaweiPairingIntent` (`HuaweiPairingIntent.swift`). The serialised form matches the
/// fixture input values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PairingIntent {
    /// No stored credential: PIN, classic op 1, then op 2.
    #[serde(rename = "firstBind")]
    FirstBind,
    /// Classic HiChain only: op 1 issued a token but op 2 was interrupted; resume with op 2.
    #[serde(rename = "resumeBind")]
    ResumeBind,
    /// A verified credential exists: op 2 with it, no PIN.
    #[serde(rename = "reconnect")]
    Reconnect,
}

impl PairingIntent {
    /// The Swift `rawValue` used by the fixtures.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FirstBind => "firstBind",
            Self::ResumeBind => "resumeBind",
            Self::Reconnect => "reconnect",
        }
    }
}

/// The authentication parameters a stored credential is bound to.
///
/// Port of `HuaweiStoredAuthenticationMode` (`HuaweiCredentials.swift`). The credential lifecycle
/// refuses a reconnect when the freshly negotiated mode differs from the stored one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticationMode {
    /// The selected exchange family.
    pub path: AuthPath,
    /// The link-parameters device support type.
    pub support_type: u8,
    /// The auth-mode byte sent in the `01/33` request (`0x00`, `0x02` or `0x04`).
    pub authentication_mode: u8,
}

/// A fact the session must act on while an authentication flow runs.
///
/// Classic HiChain emits all three. Legacy and HiChain Lite issue the pending credential
/// themselves, so they emit [`AuthEvent::PendingCredentialIssued`] and report the finished key in
/// their completion value instead of a final event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthEvent {
    /// Op 1 step 3 produced the long-term auth token. Persist it as the pending credential
    /// *before* sending the next message, as `HuaweiHiChainClassicFlow.runOperation` does.
    PendingCredentialIssued(AuthToken),
    /// The op-2 peer proofs verified, so a pending credential may be promoted. Never emitted
    /// before the watch's step-1 token and step-2 `returnCodeMac` both match.
    PeerProofsVerified,
    /// The authenticated transaction key for this session. In classic HiChain this is the op-2
    /// `hichain_return_key`; the stored long-term secret stays the op-1 auth token.
    SessionKey(SessionKey),
}

/// The key material and counter an authentication flow finished with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authenticated {
    /// The key the encrypted command channel must use.
    pub session_key: SessionKey,
    /// The transaction-encryption counter the watch reported (zero when no bond exchange ran).
    pub encryption_counter: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selector_routes_the_gadgetbridge_hi_chain3_xor_values() {
        // HuaweiAuthenticationPathSelector.select; codec.security-negotiation fixtures.
        assert_eq!(select(0x00, None), Ok(AuthPath::Legacy));
        assert_eq!(select(0x01, Some(0x0001_86a0)), Ok(AuthPath::HiChain));
        assert_eq!(select(0x02, Some(0x05)), Ok(AuthPath::HiChain));
        assert_eq!(select(0x04, Some(0x06)), Ok(AuthPath::HiChain));
        assert_eq!(select(0x02, Some(0x01)), Ok(AuthPath::HiChainLite));
        assert_eq!(select(0x03, Some(0x02)), Ok(AuthPath::HiChainLite));
        assert_eq!(
            select(0x02, Some(0x07)),
            Err(PathError::UnsupportedNegotiatedType(0x07))
        );
        assert_eq!(
            select(0x01, None),
            Err(PathError::UnsupportedNegotiatedType(-1))
        );
        assert_eq!(
            select(0x05, Some(0x01)),
            Err(PathError::UnsupportedMode(0x05))
        );
    }

    #[test]
    fn path_and_intent_strings_match_the_swift_raw_values() {
        assert_eq!(AuthPath::Legacy.as_str(), "legacy");
        assert_eq!(AuthPath::HiChainLite.as_str(), "hiChainLite");
        assert_eq!(AuthPath::HiChain.as_str(), "hiChain");
        assert_eq!(PairingIntent::FirstBind.as_str(), "firstBind");
        assert_eq!(PairingIntent::ResumeBind.as_str(), "resumeBind");
        assert_eq!(PairingIntent::Reconnect.as_str(), "reconnect");
        assert_eq!(
            serde_json::to_string(&AuthPath::HiChainLite).expect("serde"),
            "\"hiChainLite\""
        );
        let mode = AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 1,
            authentication_mode: 2,
        };
        assert_eq!(
            serde_json::to_string(&mode).expect("serde"),
            "{\"path\":\"hiChain\",\"supportType\":1,\"authenticationMode\":2}"
        );
    }

    #[test]
    fn path_errors_keep_the_swift_descriptions() {
        assert_eq!(
            PathError::UnsupportedMode(0x05).to_string(),
            "Unsupported Huawei authentication support mode 0x05."
        );
        assert_eq!(
            PathError::UnsupportedNegotiatedType(0x07).to_string(),
            "Unsupported negotiated Huawei authentication type 0x7."
        );
        assert_eq!(PathError::UnsupportedMode(0x05).kind(), "unsupportedMode");
    }
}

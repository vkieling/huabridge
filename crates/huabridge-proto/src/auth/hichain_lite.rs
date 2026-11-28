//! HiChain Lite authentication (device support types `0x01`–`0x03`). Lane B2.
//!
//! Port of the HiChain Lite branch of `HuaweiAuthenticationCoordinator.authenticate`
//! (`macos/Sources/HuaweiWatchCore/HuaweiPairingCoordinator.swift`) and of
//! `HuaweiLegacyAuthentication.makeExchange` for auth mode `0x02`
//! (`HuaweiAuthentication.swift`); spec: `devices/huawei/HuaweiCrypto.java`,
//! `service/devices/huawei/requests/{GetPincodeRequest,GetAuthRequest,GetBondParamsRequest,GetBondRequest}.java`.
//!
//! The sequence is `01/2c` (PIN, unless auth version 2), `01/13` (challenge), `01/0f` (bond
//! parameters) and `01/0e` (bond). The flow is sans-IO; session-1 feeds the replies.

use thiserror::Error;

use crate::codec::link::LinkParameters;
use crate::crypto::primitives::{AuthToken, SessionKey};
use crate::crypto::random::SecureRandom;
use crate::message::Message;

use super::legacy::{
    self, LegacyError, LegacyExchange, bond_parameters_request_payload, bond_request_payload,
    parse_bond_parameters, parse_bond_response, parse_pin_code, pin_code_request_payload,
    resolve_credential,
};
use super::path::{AuthEvent, Authenticated, PairingIntent};

/// HiChain Lite failed.
///
/// The exchange, PIN and bond failures keep their Swift descriptions through
/// [`super::legacy::LegacyError`]; only the schema-specific guard lives here.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum LiteError {
    /// The shared legacy/Lite exchange or bond step failed.
    #[error(transparent)]
    Legacy(#[from] LegacyError),
    /// The support type cannot use HiChain Lite (it is legacy, classic HiChain or unknown).
    #[error("Unsupported Huawei authentication support mode 0x{0:02x}.")]
    UnsupportedMode(u8),
    /// A reply arrived after the flow already finished.
    #[error("Huawei authentication returned a response for a different protocol step.")]
    UnexpectedStep,
}

impl LiteError {
    /// The Swift enum case name, as recorded in `fixtures/auth/*.json`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Legacy(error) => error.kind(),
            Self::UnsupportedMode(_) => "unsupportedMode",
            Self::UnexpectedStep => "unexpectedResponseStep",
        }
    }
}

/// A HiChain Lite flow step.
#[derive(Debug)]
pub enum LiteProgress {
    /// Send this message; apply `events` first.
    Send {
        /// The next `0x01` service request.
        message: Message,
        /// Credential events produced by the reply that was just consumed.
        events: Vec<AuthEvent>,
    },
    /// Authentication and the bond exchange finished.
    Complete(Authenticated),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiteStep {
    AwaitPin,
    AwaitAuth,
    AwaitBondParameters,
    AwaitBond,
    Done,
}

/// Sans-IO HiChain Lite flow.
///
/// Port of `HuaweiAuthenticationCoordinator.authenticateHiChainLite`
/// (`HuaweiPairingCoordinator.swift`). The caller supplies the parsed link parameters, the already
/// validated client identity bytes and the stored credential. A first bind without a credential
/// draws a fresh 16-byte one, as `resolveCredential` does.
pub struct LiteFlow<'a> {
    parameters: LinkParameters,
    auth_algorithm: u8,
    client_nonce: Option<[u8; 16]>,
    random: &'a dyn SecureRandom,
    intent: PairingIntent,
    serial: Vec<u8>,
    bond_address: Vec<u8>,
    device_address: String,
    credential: AuthToken,
    pending_issued: bool,
    exchange: Option<LegacyExchange>,
    step: LiteStep,
    next_counter: u32,
}

impl<'a> LiteFlow<'a> {
    /// Resolves the credential and prepares the first request.
    ///
    /// Port of the guards in `authenticateHiChainLite`: support type `0x04` is rejected, auth
    /// version 2 uses the credential instead of a PIN, and every other version starts with the
    /// PIN request.
    ///
    /// # Errors
    ///
    /// [`LiteError::UnsupportedMode`] for a support type outside `0x01`–`0x03`,
    /// [`LegacyError::PendingCredentialExists`] for `resumeBind`, the credential and exchange
    /// errors from [`super::legacy::LegacyFlow::new`], and a random failure.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        parameters: &LinkParameters,
        auth_algorithm: u8,
        client_nonce: Option<&[u8; 16]>,
        intent: PairingIntent,
        credential: Option<&AuthToken>,
        serial: &[u8],
        bond_address: &[u8],
        device_address: &str,
        random: &'a dyn SecureRandom,
    ) -> Result<Self, LiteError> {
        let support_type = parameters.device_support_type.ok_or_else(|| {
            LegacyError::MalformedResponse(
                "link-parameters response is missing device support type".to_owned(),
            )
        })?;
        if !(0x01..=0x03).contains(&support_type) {
            return Err(LiteError::UnsupportedMode(support_type));
        }
        if !(0x01..=0x04).contains(&parameters.authentication_version) {
            return Err(LegacyError::UnsupportedAuthenticationVersion(
                parameters.authentication_version,
            )
            .into());
        }
        if intent == PairingIntent::ResumeBind {
            return Err(LegacyError::PendingCredentialExists.into());
        }
        let (credential, pending_issued) = resolve_credential(intent, credential, random)?;
        let (exchange, step) = if parameters.authentication_version == 0x02 {
            let exchange = LegacyExchange::new(
                parameters,
                0x02,
                auth_algorithm,
                Some(credential.as_bytes()),
                client_nonce,
                random,
            )?;
            (Some(exchange), LiteStep::AwaitAuth)
        } else {
            (None, LiteStep::AwaitPin)
        };
        Ok(Self {
            parameters: parameters.clone(),
            auth_algorithm,
            client_nonce: client_nonce.copied(),
            random,
            intent,
            serial: serial.to_vec(),
            bond_address: bond_address.to_vec(),
            device_address: device_address.to_owned(),
            credential,
            pending_issued,
            exchange,
            step,
            next_counter: 0,
        })
    }

    /// Sends the PIN or the challenge request.
    pub fn start(&mut self) -> LiteProgress {
        let events = self.pending_event();
        let message = match self.step {
            LiteStep::AwaitPin => Message::new(
                legacy::SERVICE,
                legacy::PIN_CODE_COMMAND,
                pin_code_request_payload(),
            ),
            _ => Message::new(
                legacy::SERVICE,
                legacy::AUTH_COMMAND,
                self.exchange
                    .as_ref()
                    .map(|exchange| exchange.request_payload().to_vec())
                    .unwrap_or_default(),
            ),
        };
        LiteProgress::Send { message, events }
    }

    /// Consumes the reply to the last request.
    ///
    /// # Errors
    ///
    /// The PIN decryption error, the challenge proof error and the bond guards.
    pub fn receive(&mut self, payload: &[u8]) -> Result<LiteProgress, LiteError> {
        match self.step {
            LiteStep::AwaitPin => {
                let pin = parse_pin_code(
                    payload,
                    self.parameters.authentication_version,
                    self.parameters.encryption_method,
                )?;
                let exchange = LegacyExchange::new(
                    &self.parameters,
                    0x02,
                    self.auth_algorithm,
                    Some(pin.as_bytes()),
                    self.client_nonce.as_ref(),
                    self.random,
                )?;
                let request = exchange.request_payload().to_vec();
                self.exchange = Some(exchange);
                self.step = LiteStep::AwaitAuth;
                Ok(LiteProgress::Send {
                    message: Message::new(legacy::SERVICE, legacy::AUTH_COMMAND, request),
                    events: Vec::new(),
                })
            }
            LiteStep::AwaitAuth => {
                self.exchange
                    .as_ref()
                    .ok_or(LiteError::UnexpectedStep)?
                    .verify(payload)?;
                self.step = LiteStep::AwaitBondParameters;
                Ok(LiteProgress::Send {
                    message: Message::new(
                        legacy::SERVICE,
                        legacy::BOND_PARAMETERS_COMMAND,
                        bond_parameters_request_payload(&self.serial, &self.bond_address),
                    ),
                    events: Vec::new(),
                })
            }
            LiteStep::AwaitBondParameters => {
                let parameters = parse_bond_parameters(payload)?;
                if !parameters.requires_bond_request(true) {
                    return Err(LegacyError::UnsupportedBondingStatus(parameters.status).into());
                }
                if self.intent == PairingIntent::FirstBind && parameters.status == 0x01 {
                    return Err(LegacyError::BondStatusDoesNotMatchIntent.into());
                }
                if self.intent == PairingIntent::Reconnect && parameters.status != 0x01 {
                    return Err(LegacyError::BondRequiredForReconnect.into());
                }
                let support_type = self.parameters.device_support_type.unwrap_or_default();
                let (iv, next_counter) = crate::crypto::envelope::next_iv(
                    parameters.encryption_counter,
                    support_type,
                    self.random,
                )
                .map_err(LegacyError::from)?;
                let first_key = self
                    .exchange
                    .as_ref()
                    .ok_or(LiteError::UnexpectedStep)?
                    .first_key()
                    .to_owned();
                let payload = bond_request_payload(
                    &self.serial,
                    self.credential.as_bytes(),
                    0x02,
                    self.parameters.authentication_version,
                    &first_key,
                    self.parameters.encryption_method,
                    &self.device_address,
                    &iv,
                )?;
                self.next_counter = next_counter;
                self.step = LiteStep::AwaitBond;
                Ok(LiteProgress::Send {
                    message: Message::new(legacy::SERVICE, legacy::BOND_COMMAND, payload),
                    events: Vec::new(),
                })
            }
            LiteStep::AwaitBond => {
                parse_bond_response(payload)?;
                self.step = LiteStep::Done;
                Ok(LiteProgress::Complete(Authenticated {
                    session_key: SessionKey::new(self.credential.as_bytes().to_vec()),
                    encryption_counter: self.next_counter,
                }))
            }
            LiteStep::Done => Err(LiteError::UnexpectedStep),
        }
    }

    fn pending_event(&mut self) -> Vec<AuthEvent> {
        if self.pending_issued {
            self.pending_issued = false;
            vec![AuthEvent::PendingCredentialIssued(self.credential.clone())]
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::link;
    use crate::crypto::random::ScriptedRandom;

    fn parameters(support_type: u8, auth_version: u8) -> LinkParameters {
        let payload = [
            vec![0x01, 0x01, 0x02],
            vec![0x02, 0x02, 0x00, 0xf4],
            vec![0x03, 0x02, 0x00, 0x14],
            vec![0x04, 0x02, 0x00, 0x00],
            {
                let mut field = vec![0x05, 0x12, 0x00, auth_version];
                field.extend(0x00..0x10);
                field
            },
            vec![0x07, 0x01, support_type],
            vec![0x08, 0x01, 0x00],
            vec![0x09, 0x01, 0x00],
            vec![0x0c, 0x01, 0x00],
        ]
        .concat();
        link::parse_typed(&payload).expect("link parameters")
    }

    #[test]
    fn lite_rejects_legacy_and_classic_support_types() {
        let random = ScriptedRandom::new([vec![0x11; 16]]);
        assert_eq!(
            LiteFlow::new(
                &parameters(0x00, 0x01),
                0,
                Some(&[0x22; 16]),
                PairingIntent::FirstBind,
                None,
                b"102030",
                b"FF:FF:FF:10:20:30",
                "AA:BB:CC:DD:EE:FF",
                &random,
            )
            .map(|_| ())
            .map_err(|error| error.kind()),
            Err("unsupportedMode")
        );
        assert_eq!(
            LiteFlow::new(
                &parameters(0x04, 0x01),
                0,
                Some(&[0x22; 16]),
                PairingIntent::FirstBind,
                None,
                b"102030",
                b"FF:FF:FF:10:20:30",
                "AA:BB:CC:DD:EE:FF",
                &random,
            )
            .map(|_| ())
            .map_err(|error| error.kind()),
            Err("unsupportedMode")
        );
    }

    #[test]
    fn auth_version_two_skips_the_pin_request() {
        let random = ScriptedRandom::new([vec![0x11; 16]]);
        let credential = AuthToken::new(vec![0x33; 16]);
        let mut flow = LiteFlow::new(
            &parameters(0x02, 0x02),
            0,
            Some(&[0x22; 16]),
            PairingIntent::FirstBind,
            Some(&credential),
            b"A1B2C3",
            b"FF:FF:FF:A1:B2:C3",
            "11:22:33:44:55:66",
            &random,
        )
        .expect("flow");
        match flow.start() {
            LiteProgress::Send { message, events } => {
                assert_eq!(message.command, legacy::AUTH_COMMAND);
                assert_eq!(events, vec![AuthEvent::PendingCredentialIssued(credential)]);
            }
            LiteProgress::Complete(_) => panic!("the flow must not finish without a reply"),
        }
    }
}

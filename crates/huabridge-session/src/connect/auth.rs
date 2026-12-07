//! The B2 authentication state machines and credential events.

use huabridge_proto::auth::hichain_classic::{self as classic, ClassicFlow, ClassicProgress};
use huabridge_proto::auth::hichain_lite::{LiteFlow, LiteProgress};
use huabridge_proto::auth::legacy::{
    self as legacy_auth, LegacyBondPolicy, LegacyFlow, LegacyProgress,
};
use huabridge_proto::auth::path::{AuthEvent, AuthPath, AuthenticationMode, PairingIntent};
use huabridge_proto::codec::link::LinkParameters;
use huabridge_proto::crypto::primitives::{AuthToken, SessionKey};
use huabridge_proto::crypto::random::SecureRandom;
use huabridge_proto::message::Message;
use tokio::time::Instant;

use crate::channel::{Channel, ChannelError, Request};
use crate::credentials::{
    ClientIdentity, CredentialLifecycle, CredentialLifecycleError, PromotionEvidence,
};

use super::ConnectStage;
use super::error::{AuthError, ConnectError};
use super::flow::stage_channel;

/// What one finished authentication produced.
pub(super) struct AuthOutcome {
    pub(super) session_key: SessionKey,
    pub(super) encryption_counter: u32,
}

/// Everything the three authentication paths share.
pub(super) struct AuthContext<'a> {
    pub(super) channel: &'a mut Channel,
    pub(super) parameters: &'a LinkParameters,
    pub(super) identity: &'a ClientIdentity,
    pub(super) intent: PairingIntent,
    pub(super) selected_mode: AuthenticationMode,
    pub(super) account_id: &'a str,
    pub(super) device_address: Option<&'a str>,
    pub(super) lifecycle: &'a CredentialLifecycle<'a>,
    pub(super) random: &'a dyn SecureRandom,
    pub(super) request_id_start: u64,
    pub(super) deadline: Instant,
    pub(super) bond_policy: LegacyBondPolicy,
}

/// Runs the negotiated B2 state machine.
///
pub(super) async fn authenticate(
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
                if context.intent == PairingIntent::FirstBind {
                    // The watch's digest verified (and its bond, when required): the legacy
                    // path's only proof. Without promotion `fetch` would find no verified record.
                    context.lifecycle.promote_pending(
                        context.account_id,
                        context.device_address,
                        PromotionEvidence::LegacyAuthenticationVerified,
                    )?;
                }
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
                if context.intent == PairingIntent::FirstBind {
                    // The watch accepted the pending 16-byte credential in `01/0e`. That bond
                    // acknowledgement is the Lite path's promotion proof; without it a later
                    // connection would still see a pending record and could not reconnect.
                    context.lifecycle.promote_pending(
                        context.account_id,
                        context.device_address,
                        PromotionEvidence::HiChainLiteBondAccepted,
                    )?;
                }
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
                match lifecycle.begin_registration(&token, account_id, device_address, Some(&mode))
                {
                    Ok(()) => {}
                    // A Lite bind that never reached its bond left a pending record. It cannot be
                    // resumed (there is no op-1 token to continue from), so the retry replaces it
                    // with the fresh credential instead of being blocked for ever.
                    Err(CredentialLifecycleError::PendingCredentialExists)
                        if mode.path != AuthPath::HiChain =>
                    {
                        lifecycle.replace_pending(&token, account_id, device_address)?;
                    }
                    Err(error) => return Err(error.into()),
                }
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

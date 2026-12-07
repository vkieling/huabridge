//! The connect sequence: link parameters, negotiation, authentication, discovery, account.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use huabridge_devices::profile::DeviceProfile;
use huabridge_proto::auth::legacy::LegacyBondPolicy;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode, PairingIntent, select};
use huabridge_proto::codec::account::{self, AccountCommandError};
use huabridge_proto::codec::link::{self as link_codec, LinkParameters};
use huabridge_proto::codec::security::{self as security, SecurityError};
use huabridge_proto::codec::time;
use huabridge_proto::crypto::random::SecureRandom;
use huabridge_proto::tlv::Tlv;
use huabridge_transport::Transport;

use crate::account::Account;
use crate::capabilities::{self, SessionCapabilities};
use crate::channel::{Channel, ChannelError, EncryptedChannel, EncryptedRequest, Request};
use crate::clock::Clock;
use crate::credentials::{CredentialLifecycle, CredentialLifecycleError, CredentialStore};

use super::auth::{AuthContext, authenticate};
use super::error::ConnectError;
use super::options::{ConnectOptions, SHORT_STEP_TIMEOUT};
use super::pair::stored_credential_rejection;
use super::progress::{ProgressEvent, ProgressSink, emit};
use super::{
    AccountResponse, AccountSubmissionReport, AuthenticatedSession, BindConsent, ConnectStage,
    SessionIntent,
};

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
    submit_account: bool,
    clock: &'a dyn Clock,
    utc_offset_seconds: i32,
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
        submit_account,
        utc_offset_seconds,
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
        submit_account,
        clock,
        utc_offset_seconds,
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
        SessionIntent::MusicManage | SessionIntent::WatchfaceManage | SessionIntent::AlarmManage
    ));
    channel.set_min_request_interval(run.request_spacing);
    if !run.submit_account {
        tracing::info!(
            "diagnostic run: the 1a/05 account submission is disabled on this connection"
        );
    }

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
    let pairing_intent = choose_intent(&lifecycle, account, run.device_address, run.intent, path)?;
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
    // The profile, not LinkParams, decides whether post-auth payloads are sealed; the Fit 4 keeps
    // the envelope, several Honor and
    // older models send plaintext TLVs.
    channel.set_transactions_encrypted(profile.transactions_encrypted);
    let capabilities = capabilities::discover_all(&mut channel, profile).await?;
    emit(
        progress,
        ProgressEvent::Finished(ConnectStage::Capabilities),
    );

    // 7. Legacy pair set-time. The reference client's normal mode sets the clock once after
    // authentication; a Classic watch on the legacy path does not leave its setup screen without
    // it. Only `pair` sends it, only on the legacy path, and a missing reply never fails the pair.
    let time_set = if matches!(run.intent, SessionIntent::Pair(_)) && path == AuthPath::Legacy {
        send_set_time(&mut channel, run.clock, run.utc_offset_seconds, deadline).await
    } else {
        false
    };

    // 8. Account submission. `pair` uses the strict path that fails the run; every other
    // authenticated intent submits the same command best-effort and continues.
    let is_pair = matches!(run.intent, SessionIntent::Pair(_));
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
    } else if run.submit_account {
        send_account_step(&mut channel, account, &capabilities, deadline).await
    } else {
        None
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
        time_set,
    })
}

/// Sends `01/05` once with the host clock, best-effort.
///
/// Only the legacy `pair` step calls this. The command is written with a short reply budget so a
/// watch that ignores it costs [`SHORT_STEP_TIMEOUT`] instead of the whole connection; nothing
/// fails the pair. Returns whether the command was written: a timeout after the write still counts,
/// because the watch received it. Never logs the time or the offset.
async fn send_set_time(
    channel: &mut EncryptedChannel,
    clock: &dyn Clock,
    utc_offset_seconds: i32,
    deadline: Instant,
) -> bool {
    let seconds = u32::try_from(clock.now().timestamp().max(0)).unwrap_or(u32::MAX);
    let payload = time::set_time_payload(seconds, utc_offset_seconds);
    let request = EncryptedRequest::new(time::SERVICE, time::COMMAND, &payload)
        .with_deadline(deadline)
        .with_timeout(SHORT_STEP_TIMEOUT);
    match channel.try_request(request).await {
        Ok(_) => true,
        // The request was on the wire; only the reply was late, and the watch has the time.
        Err(ChannelError::Timeout) => true,
        Err(error) => {
            tracing::debug!(step = %"01/05", %error, "set time");
            false
        }
    }
}

/// Sends the `1a/05` account command on a non-pair connection.
///
/// The same payload the `pair` flow sends ([`account::request_payload`], gated on the watch
/// advertising `1a/05` and `1a/06`), with a 2 s step timeout as the cap. A timeout or any other
/// failure is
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
            tracing::debug!(step = %"1a/05", ok = false, %error, "account");
            return None;
        }
    };
    let request = EncryptedRequest::new(account::SERVICE, account::COMMAND, &payload)
        .ignore_unsolicited()
        .with_deadline(deadline)
        .with_timeout(SHORT_STEP_TIMEOUT);
    match channel.try_request(request).await {
        Ok(reply) => {
            let code = status_code(&reply.payload);
            tracing::debug!(step = %"1a/05", ok = code.is_none(), code = ?code, "account");
            Some(AccountSubmissionReport {
                response: AccountResponse::ReceivedButUnclassified,
                reply: Some(huabridge_proto::evidence::summarize_payload(&reply.payload)),
            })
        }
        Err(error) => {
            tracing::debug!(step = %"1a/05", ok = false, %error, "account");
            matches!(error, ChannelError::Timeout).then_some(AccountSubmissionReport {
                response: AccountResponse::SentNoReplyBeforeTimeout,
                reply: None,
            })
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
fn choose_intent(
    lifecycle: &CredentialLifecycle<'_>,
    account: &Account,
    device_address: Option<&str>,
    intent: SessionIntent,
    path: AuthPath,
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
                && path == AuthPath::HiChain
            {
                // Only classic HiChain has an op-1 token that op 2 can resume. A pending Lite
                // credential is a bind that never reached its bond, so it restarts as a first bind.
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
        SessionIntent::AlarmManage => Err(ConnectError::CredentialRequired),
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
            // A pending classic token is resumable and must not be replaced by a fresh bind. Lite
            // registers a pending credential before its challenge too, but nothing can resume it
            // after a drop, so a later pair starts over and replaces it (`apply_events`).
            if path == AuthPath::HiChain
                && lifecycle
                    .pending_credential(account_id, device_address)?
                    .is_some()
            {
                return Err(CredentialLifecycleError::PendingCredentialExists.into());
            }
            Ok(())
        }
    }
}

/// Sends `1a/05` and classifies the answer.
///
async fn submit_account(
    channel: &mut EncryptedChannel,
    account: &Account,
    capabilities: &SessionCapabilities,
) -> Result<AccountSubmissionReport, ConnectError> {
    let payload = match account::request_payload(account.id(), &capabilities.capabilities) {
        Ok(payload) => payload,
        // An older watch without the account service is paired without it, as the reference
        // client's `SendExtendedAccountRequest` skips itself. The Fit 4 advertises both commands,
        // so it always gets the account.
        Err(AccountCommandError::UnsupportedCapabilities) => {
            tracing::debug!(step = %"1a/05", "account not advertised; skipped");
            return Ok(AccountSubmissionReport {
                response: AccountResponse::NotAdvertised,
                reply: None,
            });
        }
        Err(error) => return Err(error.into()),
    };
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
                reply: Some(huabridge_proto::evidence::summarize_payload(&reply.payload)),
            })
        }
        // Authentication already succeeded and the credential is stored; only the reply is
        // missing, which is reported instead of failing the run.
        Err(ChannelError::Timeout) => Ok(AccountSubmissionReport {
            response: AccountResponse::SentNoReplyBeforeTimeout,
            reply: None,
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
pub(super) fn stage_channel(stage: ConnectStage, error: ChannelError) -> ConnectError {
    match error {
        ChannelError::Timeout => ConnectError::Timeout { stage },
        other => ConnectError::Channel {
            stage,
            detail: other,
        },
    }
}

//! Pairing from the desktop app.
//!
//! The app runs the same flow as `huabridge-cli pair --confirm-same-account-pair`: the caller must
//! confirm the same-account pairing prompt, the on-watch warning is on the Connect screen before
//! the button is enabled, and the session is opened with `SessionIntent::Pair(BindConsent::
//! Confirmed)`. Pairing is disabled in demo mode; the simulator already carries a synthetic
//! credential and must never be presented as if it had paired a real watch.

use std::sync::Arc;

use huabridge_session::clock::SystemClock;
use huabridge_session::connect::{
    BindConsent, ConnectError, ConnectOptions, ConnectStage, PAIR_RECOVERY_PAUSE,
    PairAttemptFuture, PairConnect, ProgressEvent, ProgressSink, SessionIntent, boxed_pair_attempt,
    connect_with, pair_recovering,
};
use huabridge_store::records::DeviceRecord;
use huabridge_transport::{DynTransport, TransportError};

use crate::dto::{
    ConnectionPhase, ConnectionSnapshot, PairOutcome, PairProgress, PairStage, PairingStatus,
    TraceDirection,
};
use crate::error::{CommandError, CommandResult};
use crate::opener::{SessionSetup, open_live_transport};
use crate::state::AppState;
use crate::time;

/// Receives pairing updates.
pub trait PairObserver: Send + Sync {
    /// One progress step.
    fn pair_progress(&self, progress: &PairProgress);
    /// One redacted trace line.
    fn trace(&self, event: &crate::dto::TraceEvent);
}

/// Pairs the chosen watch.
///
/// # Errors
///
/// [`CommandError::ConfirmationRequired`] when `confirmed` is false, and the account, helper or
/// credential errors the CLI reports. A refused pairing is returned as `ok: false` with the
/// watch's message.
pub async fn pair(
    state: Arc<AppState>,
    observer: Arc<dyn PairObserver>,
    device_id: String,
    confirmed: bool,
) -> CommandResult<PairOutcome> {
    if state.is_demo() {
        return Ok(PairOutcome {
            ok: false,
            device_name: Some(crate::demo::demo_device_name(state.demo_sim_model()).to_owned()),
            message: Some(CommandError::PairingDisabledInDemo.to_string()),
        });
    }
    if !confirmed {
        return Err(CommandError::ConfirmationRequired);
    }
    // Pairing opens the watch's one link, so it obeys the same slot as a sync, an upload, a delete
    // or the one startup check. The lease releases it on every return path below.
    let _operation = state.begin_pair()?;

    let identity = state.identity_for(&device_id);
    let persistable = identity.persistable();
    let name = identity.text;
    let profile_name = state.profile_name_for(&device_id);
    let setup = state.session_setup(&device_id, &profile_name)?;
    let profile = setup.profile.clone();
    state.select_device(&device_id, &name);
    let started_at = time::now_iso();

    // The shell polls `connection` after pairing; this is the snapshot it finds when the flow
    // succeeds.
    let connecting = ConnectionSnapshot {
        phase: ConnectionPhase::Connecting,
        device_id: Some(device_id.clone()),
        device_name: name.clone(),
        since: started_at,
        detail: "Opening the Bluetooth link".to_owned(),
        battery_percent: state.battery(),
        charging: false,
        pairing: PairingStatus::Unpaired,
        last_sync: None,
        model: None,
    };
    state.set_connection(connecting);

    emit(
        &state,
        observer.as_ref(),
        PairStage::Discovering,
        0.05,
        "Finding the watch",
        "Asking macOS for the paired device.",
    );
    emit(
        &state,
        observer.as_ref(),
        PairStage::Selecting,
        0.10,
        "Checking the watch",
        "Confirm Huawei Health is disconnected on the phone.",
    );

    let mut progress = PairSink {
        state: Arc::clone(&state),
        observer: Arc::clone(&observer),
    };
    // Bond before opening RFCOMM: an unpaired watch otherwise fails the implicit macOS pairing with
    // no error code to report. The watch shows the confirmation; this app answers the host side.
    if let Err(error) = crate::opener::bond_live(&device_id).await {
        let message = error.to_string();
        return Ok(failed_outcome(
            &state,
            observer.as_ref(),
            &device_id,
            &name,
            &message,
        ));
    }
    let open_address = device_id.clone();
    let mut open = move || {
        let address = open_address.clone();
        async move {
            open_live_transport(&address, crate::opener::LIVE_TIMEOUT)
                .await
                .map_err(|error| match error {
                    ConnectError::Transport(error) => error,
                    other => TransportError::Failed(other.to_string()),
                })
        }
    };
    let mut attempt = DesktopPairConnect {
        setup: &setup,
        device_id: &device_id,
    };
    let mut announce = |message: &str| {
        emit(
            &state,
            observer.as_ref(),
            PairStage::Authenticating,
            0.45,
            "Pair again",
            message,
        );
    };

    match pair_recovering(
        &mut open,
        setup.credentials.as_ref(),
        &setup.account,
        Some(&device_id),
        &mut progress,
        &mut attempt,
        &mut announce,
    )
    .await
    {
        Ok(mut session) => {
            let _pairing_intent = session.pairing_intent();
            // Pairing is over: close the RFCOMM link before the shell reads the snapshot, so a
            // successful pair never claims a session that is already gone. The stored credential is
            // the durable evidence, and the next sync opens its own connection.
            session.close().await;
            let record = {
                let mut record = DeviceRecord::new(device_id.clone());
                if persistable {
                    record.name = Some(name.clone());
                }
                record.model = Some(profile.display_name.clone());
                record.last_seen = Some(chrono::Utc::now().timestamp());
                record
            };
            state.with_database(|database| {
                database.upsert_device(&record)?;
                Ok(())
            })?;
            emit(
                &state,
                observer.as_ref(),
                PairStage::Done,
                1.0,
                "Ready to sync",
                "The credential is stored. The watch can now be read.",
            );
            state.mark_paired_idle(&device_id, &name);
            Ok(PairOutcome {
                ok: true,
                device_name: Some(name),
                message: None,
            })
        }
        Err(error) => {
            let rejected = matches!(error, ConnectError::StoredCredentialRejected { .. });
            if rejected {
                state.mark_credential_rejected(&device_id);
            } else {
                // A transport or PIN failure says nothing about the saved credential; report what
                // the credential file actually holds instead of guessing.
                state.refresh_pairing(&device_id);
            }
            Ok(failed_outcome(
                &state,
                observer.as_ref(),
                &device_id,
                &name,
                &error.to_string(),
            ))
        }
    }
}

/// The desktop app's one confirmed `pair` attempt, shared by the first try and the rebind.
struct DesktopPairConnect<'a> {
    setup: &'a SessionSetup,
    device_id: &'a str,
}

impl PairConnect for DesktopPairConnect<'_> {
    fn connect<'a>(
        &'a mut self,
        transport: DynTransport,
        progress: &'a mut dyn ProgressSink,
    ) -> PairAttemptFuture<'a> {
        let options =
            ConnectOptions::new(SessionIntent::Pair(BindConsent::Confirmed), &SystemClock)
                .with_request_spacing(huabridge_session::LIVE_REQUEST_SPACING)
                .with_device_address(self.device_id)
                .with_progress(progress);
        boxed_pair_attempt(connect_with(
            transport,
            &self.setup.profile,
            self.setup.credentials.as_ref(),
            &self.setup.account,
            options,
        ))
    }

    fn recovery_pause(&self) -> std::time::Duration {
        PAIR_RECOVERY_PAUSE
    }
}

fn failed_outcome(
    state: &AppState,
    observer: &dyn PairObserver,
    device_id: &str,
    name: &str,
    message: &str,
) -> PairOutcome {
    emit(
        state,
        observer,
        PairStage::Failed,
        1.0,
        "Pairing failed",
        message,
    );
    let failed = ConnectionSnapshot {
        phase: ConnectionPhase::Failed,
        device_id: Some(device_id.to_owned()),
        device_name: name.to_owned(),
        since: time::now_iso(),
        detail: message.to_owned(),
        battery_percent: None,
        charging: false,
        pairing: PairingStatus::Unpaired,
        last_sync: None,
        model: None,
    };
    state.set_connection(failed);
    PairOutcome {
        ok: false,
        device_name: Some(name.to_owned()),
        message: Some(message.to_owned()),
    }
}

fn emit(
    state: &AppState,
    observer: &dyn PairObserver,
    stage: PairStage,
    fraction: f64,
    title: &str,
    detail: &str,
) {
    let progress = PairProgress {
        stage,
        fraction,
        title: title.to_owned(),
        detail: detail.to_owned(),
    };
    let event = state.push_trace(crate::state::TraceLine {
        direction: TraceDirection::Event,
        area: "pair",
        service: None,
        command: None,
        label: title.to_owned(),
        length: None,
        tags: Vec::new(),
        keys: Vec::new(),
    });
    observer.trace(&event);
    observer.pair_progress(&progress);
}

/// Translates the session's connect stages into the Connect screen's steps.
struct PairSink {
    state: Arc<AppState>,
    observer: Arc<dyn PairObserver>,
}

impl PairSink {
    fn step(&self, stage: PairStage, fraction: f64, title: &str, detail: &str) {
        emit(
            &self.state,
            self.observer.as_ref(),
            stage,
            fraction,
            title,
            detail,
        );
    }
}

impl ProgressSink for PairSink {
    fn event(&mut self, event: ProgressEvent) {
        match event {
            ProgressEvent::Started(ConnectStage::LinkParameters) => self.step(
                PairStage::Connecting,
                0.25,
                "Open a Bluetooth link",
                "Link parameters asked of the watch.",
            ),
            ProgressEvent::Started(ConnectStage::DeviceStatus) => self.step(
                PairStage::Connecting,
                0.30,
                "Open a Bluetooth link",
                "Device status read.",
            ),
            ProgressEvent::Started(ConnectStage::Negotiation) => self.step(
                PairStage::Connecting,
                0.35,
                "Open a Bluetooth link",
                "Security negotiated.",
            ),
            ProgressEvent::Finished(ConnectStage::Negotiation) => self.step(
                PairStage::Connecting,
                0.40,
                "Open a Bluetooth link",
                "The link is up.",
            ),
            ProgressEvent::Started(ConnectStage::Authenticating) => self.step(
                PairStage::Authenticating,
                0.50,
                "Authenticate",
                "Accept the confirmation on the watch; decline any reset or restore prompt.",
            ),
            ProgressEvent::Finished(ConnectStage::Authenticating) => self.step(
                PairStage::Authenticating,
                0.65,
                "Authenticate",
                "The watch accepted the authentication.",
            ),
            ProgressEvent::Started(ConnectStage::Capabilities) => self.step(
                PairStage::Capabilities,
                0.75,
                "Read the feature list",
                "Capability discovery.",
            ),
            ProgressEvent::Finished(ConnectStage::Capabilities) => self.step(
                PairStage::Capabilities,
                0.90,
                "Read the feature list",
                "The watch reported its services.",
            ),
            ProgressEvent::Started(ConnectStage::AccountSubmission) => self.step(
                PairStage::Done,
                0.95,
                "Store the credential",
                "Submitting the account id the CLI sends.",
            ),
            ProgressEvent::Finished(ConnectStage::AccountSubmission) => self.step(
                PairStage::Done,
                0.99,
                "Store the credential",
                "The watch answered the account command.",
            ),
            ProgressEvent::Finished(_) => {}
            ProgressEvent::Failed { stage, .. } => self.step(
                PairStage::Failed,
                1.0,
                "Pairing failed",
                &format!("The session failed at {}.", stage.as_str()),
            ),
        }
    }
}

use serde_json::{Map, Value};

use huabridge_session::connect::{ProgressEvent, ProgressSink};

use crate::backend::Backend;
use crate::output::{CliError, emit};

use super::util::resolve_account;

/// `pair`: one same-account attempt, plus one stale-pairing recovery, with the on-watch prompt
/// warning first.
///
/// The confirmation flag is checked
/// before any account or transport work. When the watch rejects a verified credential, the shared
/// recovery backs the record up, retires it and does one first bind; every other failure stands.
///
/// # Errors
///
/// [`CliError::Usage`] without `--confirm-same-account-pair`; [`CliError::Failure`] when the
/// account is unconfigured or the session fails.
pub async fn pair(backend: &mut Backend, confirm: bool) -> Result<(), CliError> {
    if !confirm {
        return Err(CliError::usage(
            "pair can change the watch's trust state; re-run with --confirm-same-account-pair",
        ));
    }
    let resolved = resolve_account()?;
    eprintln!(
        "Same-account pairing with {}. Accept the pairing confirmation on the watch; DECLINE any reset/restore prompt. One stale-pairing rebind may follow; nothing else is retried.",
        resolved.account.masked()
    );
    // Resolve the model before connecting, as fetch does: the live backend learns the profile
    // from the paired device name (the simulator sets it up front).
    backend.prepare_session().await?;
    // Bond before opening RFCOMM: an unpaired watch otherwise fails the implicit macOS pairing.
    backend.ensure_bonded().await?;
    let mut progress = StderrProgress;
    let mut announce = |message: &str| eprintln!("… {message}");
    let mut connected = backend
        .connect_pair(&resolved.account, &mut progress, &mut announce)
        .await?;
    let session = &connected.session;
    let capabilities = &session.capabilities().capabilities;
    let supported_services: Vec<Value> = capabilities
        .supported_services
        .iter()
        .map(|service| Value::String(format!("0x{service:02x}")))
        .collect();
    let account_response = session
        .account_report()
        .map_or("unknown", |report| report.response.as_str());
    let mut result = Map::new();
    result.insert(
        "device".to_owned(),
        Value::String(backend.device_name().to_owned()),
    );
    result.insert(
        "intent".to_owned(),
        Value::String(session.pairing_intent_name().to_owned()),
    );
    result.insert(
        "authenticationPath".to_owned(),
        Value::String(session.authentication_path().as_str().to_owned()),
    );
    result.insert("authenticated".to_owned(), Value::Bool(true));
    let account_sent = session
        .account_report()
        .is_some_and(|report| report.response.was_sent());
    result.insert("accountSubmitted".to_owned(), Value::Bool(account_sent));
    result.insert(
        "accountResponse".to_owned(),
        Value::String(account_response.to_owned()),
    );
    result.insert(
        "supportedServices".to_owned(),
        Value::Array(supported_services),
    );
    result.insert(
        "expandedCapabilityCount".to_owned(),
        Value::from(capabilities.expanded_capability_ids.len()),
    );
    result.insert(
        "settingsOrTimeWritten".to_owned(),
        Value::Bool(session.time_set()),
    );
    // Swift always emits pair as JSON.
    emit(&result, true, || {});
    connected.session.close().await;
    Ok(())
}

/// Progress lines for `pair`, printed to stderr as the Swift closures do.
struct StderrProgress;

impl ProgressSink for StderrProgress {
    fn event(&mut self, event: ProgressEvent) {
        if let Some(line) = crate::backend::describe_progress(&event) {
            eprintln!("{line}");
        }
    }
}

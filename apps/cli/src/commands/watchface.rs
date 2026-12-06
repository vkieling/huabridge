use serde_json::{Map, Value};

use huabridge_proto::codec::watchface::WatchfaceOperation;
use huabridge_session::credentials::CredentialLifecycle;
use huabridge_session::watchface_manage::{UNREACHABLE_MANAGE_NOTE, WatchfaceManageRequest};

use crate::backend::Backend;
use crate::output::{CliError, emit};

use super::util::{credential_required, require_write_support, resolve_account};

/// Options of one `watchfaces activate|delete` command.
#[derive(Debug, Clone)]
pub struct WatchfaceManageArgs {
    /// File name from `fetch watchfaces`, or its display name.
    pub name: String,
    /// Operation to send.
    pub operation: WatchfaceOperation,
    /// `--confirm`: required before a delete opens a connection.
    pub confirm: bool,
    /// `--experimental-ok`: acknowledge an experimental model's inherited behaviour.
    pub experimental_ok: bool,
}

/// `watchfaces activate|delete`: one `27/03` operation with a list read before and after it.
///
/// A delete without `--confirm` never connects. With a confirmed delete, the command checks the
/// stored credential, opens one [`huabridge_session::connect::SessionIntent::WatchfaceManage`] session
/// through [`Backend::open_watchface_manage`] and runs
/// [`huabridge_session::watchface_manage::manage`] once. The session refuses a factory face and the
/// current face before it sends anything, and the desktop shows the same rules. Nothing is retried
/// and there is no second connection.
///
/// # Errors
///
/// [`CliError::Usage`] for an empty name or an unconfirmed delete; [`CliError::Failure`] when the
/// account or credential is missing, the session cannot open, or the watch refuses the operation.
pub async fn watchface_manage(
    backend: &mut Backend,
    args: &WatchfaceManageArgs,
    json: bool,
) -> Result<(), CliError> {
    let name = args.name.trim();
    if name.is_empty() {
        return Err(CliError::usage(
            "watchfaces needs a file name from `fetch watchfaces` or a display name",
        ));
    }
    if args.operation == WatchfaceOperation::Delete && !args.confirm {
        return Err(CliError::usage(
            "watchfaces delete removes the face from the watch; re-run with --confirm",
        ));
    }

    // The change needs an authenticated session; like `fetch`, this never binds or finishes a bind.
    let resolved = resolve_account()?;
    let lifecycle = CredentialLifecycle::new(backend.store());
    match lifecycle.verified_credential(resolved.account.id(), Some(backend.address())) {
        Ok(Some(_)) => {}
        Ok(None) => return Err(credential_required()),
        Err(error) => return Err(CliError::failure(error.to_string())),
    }
    let profile = backend.prepare_session().await?;
    require_write_support(&profile, args.experimental_ok)?;
    eprintln!(
        "This changes your watch: {} one face.",
        match args.operation {
            WatchfaceOperation::Activate => "activates",
            WatchfaceOperation::Delete => "deletes",
        }
    );

    let mut connected = backend
        .open_watchface_manage(&resolved.account, &profile)
        .await
        .map_err(|error| {
            if error.is_unreachable() {
                CliError::failure(UNREACHABLE_MANAGE_NOTE)
            } else {
                CliError::failure(error.to_string())
            }
        })?;
    let request = WatchfaceManageRequest {
        operation: args.operation,
        target: name.to_owned(),
    };
    let outcome =
        huabridge_session::watchface_manage::manage(&mut connected.session, &request).await;
    connected.session.close().await;
    let outcome = outcome.map_err(|error| CliError::failure(error.description()))?;

    let mut result = Map::new();
    result.insert("ok".to_owned(), Value::Bool(true));
    result.insert(
        "operation".to_owned(),
        Value::String(outcome.operation.name().to_owned()),
    );
    result.insert(
        "fileName".to_owned(),
        Value::String(outcome.file_name.clone()),
    );
    result.insert("acknowledged".to_owned(), Value::Bool(outcome.acknowledged));
    result.insert(
        "resultCode".to_owned(),
        outcome.result_code.map_or(Value::Null, Value::from),
    );
    result.insert(
        "activeAfter".to_owned(),
        outcome
            .active_after
            .clone()
            .map_or(Value::Null, Value::String),
    );
    result.insert(
        "faces".to_owned(),
        serde_json::to_value(&outcome.faces).map_err(|error| {
            CliError::failure(format!("the face list could not be written: {error}"))
        })?,
    );
    result.insert(
        "names".to_owned(),
        serde_json::to_value(&outcome.names).map_err(|error| {
            CliError::failure(format!("the names could not be written: {error}"))
        })?,
    );
    result.insert(
        "elapsedMs".to_owned(),
        Value::from(u64::try_from(outcome.elapsed.as_millis()).unwrap_or(u64::MAX)),
    );
    emit(&result, json, || {
        match outcome.operation {
            WatchfaceOperation::Activate => println!("Activated {}.", outcome.file_name),
            WatchfaceOperation::Delete => println!("Deleted {} from the watch.", outcome.file_name),
        }
        if let Some(active) = outcome.active_after.as_deref() {
            println!("The watch now shows {active}.");
        } else {
            println!("The watch flagged no active face after the change.");
        }
        println!(
            "{} installed face{} remain.",
            outcome.faces.len(),
            if outcome.faces.len() == 1 { "" } else { "s" }
        );
        println!("Run `fetch watchfaces` to store the list.");
    });
    Ok(())
}
